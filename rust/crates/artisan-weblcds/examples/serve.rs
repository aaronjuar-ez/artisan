//! Serves the WebLCDs page on a port and pushes a slowly rising sample roast.
//!
//! `cargo run -p artisan-weblcds --example serve -- 8080`, then open
//! http://localhost:8080/artisan in a browser.

use artisan_weblcds::{LcdStyle, LcdValues, WebLcdServer};
use std::time::Duration;

#[tokio::main]
async fn main() {
    let port: u16 = std::env::args().nth(1).and_then(|p| p.parse().ok()).unwrap_or(8080);
    let mut server = WebLcdServer::new(LcdStyle::default()).expect("valid style");
    let addr = server.start(port).await.expect("start server");
    println!("serving http://{addr}/artisan");
    let mut t: u32 = 0;
    loop {
        let bt = 150.0 + f64::from(t) * 0.2;
        server.push(&LcdValues {
            bt: Some(format!("{bt:.1}")),
            et: Some(format!("{:.1}", bt + 25.0)),
            time: Some(format!("{:02}:{:02}", t / 60, t % 60)),
            alert: None,
        });
        t += 1;
        tokio::time::sleep(Duration::from_secs(1)).await;
    }
}
