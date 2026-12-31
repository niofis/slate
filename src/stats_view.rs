use crate::stats::{StatsSummary, TopEntry};

fn esc(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for c in value.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            _ => out.push(c),
        }
    }
    out
}

fn table(title: &str, entries: &[TopEntry], show_last: bool) -> String {
    let mut html = format!("<h2>{}</h2><table border=\"1\" cellpadding=\"5\"><tr><th>Name</th><th>Count</th>", esc(title));

    if show_last {
        html.push_str("<th>Last Seen</th>");
    }
    html.push_str("</tr>");

    for e in entries {
        html.push_str(&format!("<tr><td>{}</td><td>{}</td>", esc(&e.name), e.count));

        if show_last {
            html.push_str(&format!("<td>{}</td>", esc(&e.last)));
        }
        html.push_str("</tr>");
    }

    html.push_str("</table>");
    html
}

pub fn render(summary: &StatsSummary) -> String {
    let mut html = String::from("<html><head><title>Slate Stats</title></head><body>");
    html.push_str("<h1>Statistics</h1><table border=\"1\" cellpadding=\"5\"><tr><th></th><th>Value</th></tr>");
    html.push_str(&format!("<tr><td>Total visitors</td><td>{}</td></tr>", summary.unique_visitors));
    html.push_str(&format!("<tr><td>Total visits</td><td>{}</td></tr>", summary.total_visits));
    html.push_str("</table>");

    html.push_str(&table("Top Pages", &summary.top_pages, false));
    html.push_str(&table("Top Resources", &summary.top_resources, false));
    html.push_str(&table("Top Visitors", &summary.top_visitors, true));
    html.push_str(&table("Top 404s", &summary.top_404s, true));

    html.push_str("</body></html>");
    html
}
