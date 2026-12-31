use std::sync::mpsc::{channel, Sender};

use actix_web::{
    web::{self},
    App, HttpRequest, HttpResponse, HttpServer, Responder,
};
use log::info;

use crate::{
    stats::StatsManager,
    types::{GetContentMessage, UrlPath, WebContent, WebResponse},
};

pub async fn start(
    sender: Sender<GetContentMessage>,
    stats_manager: StatsManager,
) -> std::io::Result<()> {
    println!("Server started on 127.0.0.1:8080");
    HttpServer::new(move || {
        App::new()
            .app_data(web::Data::new(sender.clone()))
            .app_data(web::Data::new(stats_manager.clone()))
            .default_service(web::to(index))
    })
    .bind(("127.0.0.1", 8080))?
    .run()
    .await
}

async fn index(
    ctx: web::Data<Sender<GetContentMessage>>,
    stats: web::Data<StatsManager>,
    req: HttpRequest,
) -> impl Responder {
    let route = req.path().to_string();

    if route == stats.stats_path() {
        return HttpResponse::Ok()
            .append_header(("Content-Type", "text/html"))
            .body(crate::stats_view::render(&stats.get_summary()));
    }

    let method = req.method().to_string();
    let client_ip = req
        .connection_info()
        .realip_remote_addr()
        .unwrap_or("unknown")
        .to_string();

    let (tx, rx) = channel();
    ctx.send(GetContentMessage(UrlPath(route.clone()), tx.clone()))
        .unwrap();
    let response = rx.recv().unwrap();

    let http_response = match response {
        WebResponse::NotFound => {
            // Record 404 error for analysis
            stats.record_404_error(&route);
            HttpResponse::NotFound().finish()
        }
        WebResponse::Redirect(url) => HttpResponse::TemporaryRedirect()
            .append_header(("Location", url))
            .finish(),
        WebResponse::Content(content) => {
            // Record visit statistics for successful content delivery
            if client_ip != "unknown" {
                stats.record_visit(&client_ip, &route);
            }

            match content {
                WebContent::Html(html) => HttpResponse::Ok()
                    .append_header(("Content-Type", "text/html"))
                    .append_header(("Cross-Origin-Opener-Policy", "same-origin"))
                    .append_header(("Cross-Origin-Embedder-Policy", "require-corp"))
                    .body(html),
                WebContent::Css(css) => HttpResponse::Ok()
                    .append_header(("Content-Type", "text/css"))
                    .body(css),
                WebContent::JavaScript(js) => HttpResponse::Ok()
                    .append_header(("Content-Type", "application/javascript"))
                    .body(js),
                WebContent::Jpeg(jpeg) => HttpResponse::Ok()
                    .append_header(("Content-Type", "image/jpeg"))
                    .body(jpeg),
                WebContent::Png(png) => HttpResponse::Ok()
                    .append_header(("Content-Type", "image/png"))
                    .body(png),
                WebContent::Wasm(wasm) => HttpResponse::Ok()
                    .append_header(("Content-Type", "application/wasm"))
                    .body(wasm),
                WebContent::Ico(ico) => HttpResponse::Ok()
                    .append_header(("Content-Type", "image/ico"))
                    .body(ico),
                WebContent::Svg(svg) => HttpResponse::Ok()
                    .append_header(("Content-Type", "image/svg"))
                    .body(svg),
                WebContent::Woff2(woff2) => HttpResponse::Ok()
                    .append_header(("Content-Type", "font/woff2"))
                    .body(woff2),
                WebContent::Zip(zip) => HttpResponse::Ok()
                    .append_header(("Content-Type", "application/zip"))
                    .body(zip),
            }
        }
    };

    let status_code = http_response.status().as_u16();
    info!("{} - {} {} {}", client_ip, method, route, status_code);

    http_response
}
