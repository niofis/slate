use chrono::prelude::*;
use log::{debug, error, info};
use rusqlite::{Connection, Result};
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

const TOP_N: i64 = 10;

#[derive(Debug, Default)]
pub struct TopEntry {
    pub name: String,
    pub count: i64,
    pub last: String,
}

#[derive(Debug, Default)]
pub struct StatsSummary {
    pub unique_visitors: i64,
    pub total_visits: i64,
    pub top_pages: Vec<TopEntry>,
    pub top_resources: Vec<TopEntry>,
    pub top_visitors: Vec<TopEntry>,
    pub top_404s: Vec<TopEntry>,
}

fn is_resource(url: &str) -> bool {
    let last = url.rsplit('/').next().unwrap_or("");
    match last.rfind('.') {
        // Require a character after the dot, so "/path." is not a resource.
        Some(dot) => dot + 1 < last.len(),
        None => false,
    }
}

fn ranked_urls(db: &Connection) -> Vec<TopEntry> {
    db.prepare("SELECT url, visit_count, '' FROM page_ranking ORDER BY visit_count DESC")
        .and_then(|mut stmt| {
            let entries = stmt
                .query_map([], |row| {
                    Ok(TopEntry {
                        name: row.get(0)?,
                        count: row.get(1)?,
                        last: row.get(2)?,
                    })
                })
                .map(|rows| rows.filter_map(Result::ok).collect())?;
            Ok(entries)
        })
        .unwrap_or_default()
}

/// Not cryptographically strong; only keeps the route unlisted.
fn generate_token() -> String {
    let mut x: u128 = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos() as u128)
        .unwrap_or(0);
    x ^= (std::process::id() as u128) << 64;
    for _ in 0..4 {
        x = (x ^ (x >> 30)).wrapping_mul(0xbf58476d1ce4e5b9);
        x = (x ^ (x >> 27)).wrapping_mul(0x94d049bb133111eb);
        x ^= x >> 31;
    }
    let hex = format!("{:032x}", x);
    format!(
        "{}-{}-{}-{}-{}",
        &hex[0..8],
        &hex[8..12],
        &hex[12..16],
        &hex[16..20],
        &hex[20..32]
    )
}

fn top_entries(db: &Connection, sql: &str) -> Vec<TopEntry> {
    db.prepare(sql)
        .and_then(|mut stmt| {
            let entries = stmt
                .query_map([TOP_N], |row| {
                    Ok(TopEntry {
                        name: row.get(0)?,
                        count: row.get(1)?,
                        last: row.get(2)?,
                    })
                })
                .map(|rows| rows.filter_map(Result::ok).collect())?;
            Ok(entries)
        })
        .unwrap_or_default()
}

fn total(db: &Connection, sql: &str) -> i64 {
    db.query_row(sql, [], |row| row.get::<_, Option<i64>>(0))
        .ok()
        .flatten()
        .unwrap_or(0)
}

#[derive(Debug, Clone)]
pub struct StatsManager {
    db: Arc<Mutex<Connection>>,
    stats_path: String,
}

impl StatsManager {
    pub fn new(db_path: &str) -> Result<Self> {
        let conn = Connection::open(db_path)?;

        // Create tables if they don't exist
        conn.execute(
            "CREATE TABLE IF NOT EXISTS unique_visitors (
                ip_address TEXT PRIMARY KEY,
                last_visit TEXT NOT NULL,
                visit_count INTEGER NOT NULL DEFAULT 0
            )",
            [],
        )?;

        conn.execute(
            "CREATE TABLE IF NOT EXISTS page_ranking (
                url TEXT PRIMARY KEY,
                visit_count INTEGER NOT NULL DEFAULT 0
            )",
            [],
        )?;

        conn.execute(
            "CREATE TABLE IF NOT EXISTS detailed_visits (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                ip_address TEXT NOT NULL,
                url TEXT NOT NULL,
                timestamp TEXT NOT NULL
            )",
            [],
        )?;

        conn.execute(
            "CREATE TABLE IF NOT EXISTS error_404 (
                url TEXT PRIMARY KEY,
                access_count INTEGER NOT NULL DEFAULT 0,
                last_access TEXT NOT NULL
            )",
            [],
        )?;

        info!("Statistics database initialized at {}", db_path);

        let stats_path = format!("/stats/{}", generate_token());
        info!("Stats path: {}", stats_path);
        if let Err(e) = std::fs::write("./stats.url", format!("{}\n", stats_path)) {
            error!("Failed to write stats.url: {}", e);
        }

        Ok(StatsManager {
            db: Arc::new(Mutex::new(conn)),
            stats_path,
        })
    }

    pub fn stats_path(&self) -> &str {
        &self.stats_path
    }

    pub fn get_summary(&self) -> StatsSummary {
        let db = match self.db.lock() {
            Ok(db) => db,
            Err(_) => return StatsSummary::default(),
        };

        let urls = ranked_urls(&db);
        let mut top_pages = Vec::new();
        let mut top_resources = Vec::new();
        for entry in urls {
            if is_resource(&entry.name) {
                if top_resources.len() < TOP_N as usize {
                    top_resources.push(entry);
                }
            } else if top_pages.len() < TOP_N as usize {
                top_pages.push(entry);
            }
        }

        StatsSummary {
            unique_visitors: total(&db, "SELECT COUNT(*) FROM unique_visitors"),
            total_visits: total(&db, "SELECT COALESCE(SUM(visit_count), 0) FROM unique_visitors"),
            top_pages,
            top_resources,
            top_visitors: top_entries(
                &db,
                "SELECT ip_address, visit_count, last_visit FROM unique_visitors ORDER BY visit_count DESC LIMIT ?1",
            ),
            top_404s: top_entries(
                &db,
                "SELECT url, access_count, last_access FROM error_404 ORDER BY access_count DESC LIMIT ?1",
            ),
        }
    }

    pub fn record_visit(&self, ip_address: &str, url: &str) {
        if let Err(e) = self.record_visit_internal(ip_address, url) {
            error!(
                "Failed to record visit for {} on {}: {}",
                ip_address, url, e
            );
        }
    }

    pub fn record_404_error(&self, url: &str) {
        if let Err(e) = self.record_404_error_internal(url) {
            error!("Failed to record 404 error for {}: {}", url, e);
        }
    }

    fn record_visit_internal(&self, ip_address: &str, url: &str) -> Result<()> {
        let db = self.db.lock().map_err(|e| {
            rusqlite::Error::SqliteFailure(
                rusqlite::ffi::Error::new(rusqlite::ffi::SQLITE_BUSY),
                Some(format!("Failed to acquire lock: {}", e)),
            )
        })?;

        let now = Utc::now().to_rfc3339();

        // Update unique visitors
        db.execute(
            "INSERT INTO unique_visitors (ip_address, last_visit, visit_count) VALUES (?1, ?2, 1)
             ON CONFLICT(ip_address) DO UPDATE SET
             last_visit = ?2,
             visit_count = visit_count + 1",
            [ip_address, &now],
        )?;

        // Update page ranking
        db.execute(
            "INSERT INTO page_ranking (url, visit_count) VALUES (?1, 1)
             ON CONFLICT(url) DO UPDATE SET visit_count = visit_count + 1",
            [url],
        )?;

        // Insert detailed visit
        db.execute(
            "INSERT INTO detailed_visits (ip_address, url, timestamp) VALUES (?1, ?2, ?3)",
            [ip_address, url, &now],
        )?;

        debug!("Recorded visit: {} -> {}", ip_address, url);
        Ok(())
    }

    fn record_404_error_internal(&self, url: &str) -> Result<()> {
        let db = self.db.lock().map_err(|e| {
            rusqlite::Error::SqliteFailure(
                rusqlite::ffi::Error::new(rusqlite::ffi::SQLITE_BUSY),
                Some(format!("Failed to acquire lock: {}", e)),
            )
        })?;

        let now = Utc::now().to_rfc3339();

        // Update 404 errors tracking
        db.execute(
            "INSERT INTO error_404 (url, access_count, last_access) VALUES (?1, 1, ?2)
             ON CONFLICT(url) DO UPDATE SET
             access_count = access_count + 1,
             last_access = ?2",
            [url, &now],
        )?;

        debug!("Recorded 404 error: {}", url);
        Ok(())
    }

    pub fn get_page_stats(&self, url: &str) -> Option<i64> {
        if let Ok(db) = self.db.lock() {
            let mut stmt = db
                .prepare("SELECT visit_count FROM page_ranking WHERE url = ?1")
                .ok()?;
            let result: Result<i64> = stmt.query_row([url], |row| row.get(0));
            result.ok()
        } else {
            None
        }
    }

    pub fn get_unique_visitor_count(&self) -> Option<i64> {
        if let Ok(db) = self.db.lock() {
            let mut stmt = db.prepare("SELECT COUNT(*) FROM unique_visitors").ok()?;
            let result: Result<i64> = stmt.query_row([], |row| row.get(0));
            result.ok()
        } else {
            None
        }
    }
}
