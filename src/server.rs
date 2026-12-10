use std::{
    fs,
    io::{BufRead, BufReader, Read, Write, prelude::*},
    net::{TcpListener, TcpStream},
    sync::{mpsc, Arc, Mutex},
    thread,
    time::Duration,
};
use rand::seq::IndexedRandom;
use crate::targets::{Target};

struct Worker {
    id: usize,
    thread: thread::JoinHandle<()>,
}

impl Worker {
    fn new(id: usize, receiver: Arc<Mutex<mpsc::Receiver<Job>>>) -> Worker {
        let thread = thread::spawn(move || {
            loop {
                let message = receiver.lock().unwrap().recv();

                match message {
                    Ok(job) => {
                        println!("[LOG] Worker {id} got a job; executing.");

                        job();
                    }
                    Err(_) => {
                        println!("[LOG] Worker {id} disconnected; shutting down.");
                        break;
                    }
                }
            }
        });

        Worker { id, thread }
    }
}

pub struct ThreadPool {
    workers: Vec<Worker>,
    sender: Option<mpsc::Sender<Job>>,
}

type Job = Box<dyn FnOnce() + Send + 'static>;

impl ThreadPool {
    /// Create a new ThreadPool.
    ///
    /// The size is the number of threads in the pool.
    ///
    /// # Panics
    ///
    /// The `new` function will panic if the size is zero.
    pub fn new(size: usize) -> ThreadPool {
        assert!(size > 0);

        let (sender, receiver) = mpsc::channel();

        let receiver = Arc::new(Mutex::new(receiver));

        let mut workers = Vec::with_capacity(size);

        for id in 0..size {
            workers.push(Worker::new(id, Arc::clone(&receiver)));
        }

        ThreadPool {
            workers,
            sender: Some(sender),
        }
    }

    pub fn execute<F>(&self, f: F)
    where
        F: FnOnce() + Send + 'static,
    {
        let job = Box::new(f);

        self.sender.as_ref().unwrap().send(job).unwrap();
    }
}

impl Drop for ThreadPool {
    fn drop(&mut self) {
        drop(self.sender.take());

        for worker in self.workers.drain(..) {
            println!("Shutting down worker {}", worker.id);

            worker.thread.join().unwrap();
        }
    }
}

pub fn handle_connection(
    mut stream: TcpStream,
    shared_api_key: Arc<Mutex<Option<String>>>,
    shared_targets: Arc<Mutex<Vec<Target>>>,
) {
    // drop speculative browser TCP connections quickly to avoid ThreadPool strain
    let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(2)));

    let mut reader = BufReader::new(&mut stream);

    let mut request_line = String::new();
    if reader.read_line(&mut request_line).is_err() || request_line.is_empty() {
        return;
    }

    let mut content_length: usize = 0;
    loop {
        let mut header_line = String::new();
        if reader.read_line(&mut header_line).is_err()
            || header_line == "\r\n"
            || header_line.is_empty()
        {
            break;
        }
        if let Some((name, val)) = header_line.split_once(':') {
            if name.trim().eq_ignore_ascii_case("Content-Length") {
                content_length = val.trim().parse().unwrap_or(0);
            }
        }
    }

    // Extract the path (e.g., "/", "/submit", or "/targets?min_ff=2.5")
    let path = request_line
        .split_whitespace()
        .nth(1)
        .unwrap_or("/");

    if request_line.starts_with("GET / ") {
        let html = include_str!("../static/index.html");
        send_html(&mut stream, "HTTP/1.1 200 OK", html);
    } else if request_line.starts_with("GET /favicon.ico") {
        let _ = stream.write_all(b"HTTP/1.1 204 No Content\r\nConnection: close\r\n\r\n");
        return;
    } else if request_line.starts_with("POST /submit ") {
        let mut body_buf = vec![0u8; content_length];
        if reader.read_exact(&mut body_buf).is_ok() {
            let form_body = String::from_utf8_lossy(&body_buf);
            if let Some(key) = extract_api_key(&form_body) {
                println!("[LOG] Received valid 16-char API key from client.");
                *shared_api_key.lock().unwrap() = Some(key);

                // 303 Redirect to /targets so browser loads the target list cleanly
                let redirect = "HTTP/1.1 303 See Other\r\nLocation: /targets\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
                let _ = stream.write_all(redirect.as_bytes());
                return;
            }
        }
        send_html(
            &mut stream,
            "HTTP/1.1 400 Bad Request",
            "<html><body><h3>Invalid key: must be 16 alphanumeric characters.</h3><a href='/'>Back</a></body></html>",
        );
    } else if request_line.starts_with("GET /targets") {
        let key_connected = shared_api_key.lock().unwrap().is_some();

        // Redirect back to home ("/") if no API key has been supplied yet
        if !key_connected {
            let redirect = "HTTP/1.1 303 See Other\r\nLocation: /\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
            let _ = stream.write_all(redirect.as_bytes());
            return;
        }

        // Snapshot matching targets, sample up to 10 randomly, and drop the Mutex
        let bounds = parse_query_filters(path);
        let clean_url = bounds.to_clean_url();

        if path != clean_url {
            let redirect = format!(
                "HTTP/1.1 303 See Other\r\nLocation: {clean_url}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
            );
            let _ = stream.write_all(redirect.as_bytes());
            return;
        }

        let (total_matches, sampled): (usize, Vec<Target>) = {
            let targets = shared_targets.lock().unwrap();
            let matching: Vec<&Target> = targets
                .iter()
                .filter(|t| {
                    t.estimated_ff >= bounds.min_ff
                        && t.estimated_ff <= bounds.max_ff
                        && t.estimated_stats >= bounds.min_stats
                        && t.estimated_stats <= bounds.max_stats
                })
                .collect();

            let total = matching.len();
            let mut rng = rand::rng();
            let mut chosen: Vec<Target> = matching
                .sample(&mut rng, 10)
                .map(|&t| t.clone())
                .collect();

            chosen.sort_by(|a, b| b.estimated_ff.total_cmp(&a.estimated_ff));
            (total, chosen)
        };

        let html = render_targets_page(&sampled, total_matches, key_connected, &bounds);
        send_html(&mut stream, "HTTP/1.1 200 OK", &html);
    } else {
        send_html(&mut stream, "HTTP/1.1 404 Not Found", "<h1>404 Not Found</h1>");
    }
}

fn send_html(stream: &mut TcpStream, status_line: &str, body: &str) {
    let response = format!(
        "{status_line}\r\nContent-Type: text/html; charset=UTF-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    let _ = stream.write_all(response.as_bytes());
}

fn extract_api_key(form_body: &str) -> Option<String> {
    for pair in form_body.split('&') {
        if let Some((k, v)) = pair.split_once('=') {
            if k == "api_key" {
                let trimmed = v.trim();
                if trimmed.len() == 16 && trimmed.chars().all(|c| c.is_ascii_alphanumeric()) {
                    return Some(trimmed.to_string());
                }
            }
        }
    }
    None
}

struct FilterBounds {
    min_ff: f64,
    max_ff: f64,
    min_stats: u64,
    max_stats: u64,
    min_stats_raw: String,
    max_stats_raw: String,
}

impl FilterBounds {
    /// reconstructs a clean, sanitized `/targets?...` URL containing only valid parameters
    fn to_clean_url(&self) -> String {
        let mut params = Vec::new();

        if self.min_ff.is_finite() && self.min_ff > 0.0 {
            params.push(format!("min_ff={}", self.min_ff));
        }
        if self.max_ff.is_finite() {
            params.push(format!("max_ff={}", self.max_ff));
        }
        if self.min_stats > 0 && !self.min_stats_raw.is_empty() {
            params.push(format!("min_stats={}", self.min_stats_raw));
        }
        if self.max_stats < u64::MAX && !self.max_stats_raw.is_empty() {
            params.push(format!("max_stats={}", self.max_stats_raw));
        }

        if params.is_empty() {
            "/targets".to_string()
        } else {
            format!("/targets?{}", params.join("&"))
        }
    }
}

fn parse_stat_input(raw: &str) -> Option<u64> {
    // Handle URL-encoded '+' or spaces if someone types "1.5 b"
    let cleaned = raw.replace('+', "").trim().to_string();
    if cleaned.is_empty() {
        return None;
    }

    let (num_part, multiplier) = match cleaned.chars().last() {
        Some('k' | 'K') => (&cleaned[..cleaned.len() - 1], 1_000.0),
        Some('m' | 'M') => (&cleaned[..cleaned.len() - 1], 1_000_000.0),
        Some('b' | 'B') => (&cleaned[..cleaned.len() - 1], 1_000_000_000.0),
        Some('t' | 'T') => (&cleaned[..cleaned.len() - 1], 1_000_000_000_000.0),
        _ => (cleaned.as_str(), 1.0),
    };

    let val: f64 = num_part.trim().parse().ok()?;
    if val.is_sign_negative() || !val.is_finite() {
        return None;
    }

    Some((val * multiplier).round() as u64)
}

fn parse_query_filters(path: &str) -> FilterBounds {
    let mut bounds = FilterBounds {
        min_ff: 0.0,
        max_ff: f64::INFINITY,
        min_stats: 0,
        max_stats: u64::MAX,
        min_stats_raw: String::new(),
        max_stats_raw: String::new(),
    };

    if let Some((_, query)) = path.split_once('?') {
        for pair in query.split('&') {
            if let Some((k, v)) = pair.split_once('=') {
                let v = v.trim();
                if v.is_empty() {
                    continue;
                }
                match k {
                    "min_ff" => bounds.min_ff = v.parse().unwrap_or(0.0),
                    "max_ff" => bounds.max_ff = v.parse().unwrap_or(f64::INFINITY),
                    "min_stats" => {
                        if let Some(parsed) = parse_stat_input(v) {
                            bounds.min_stats = parsed;
                            bounds.min_stats_raw = v.replace('+', "").trim().to_ascii_lowercase();
                        }
                    }
                    "max_stats" => {
                        if let Some(parsed) = parse_stat_input(v) {
                            bounds.max_stats = parsed;
                            bounds.max_stats_raw = v.replace('+', "").trim().to_ascii_lowercase();
                        }
                    }
                    _ => {}
                }
            }
        }
    }
    bounds
}

fn format_compact_stats(stats: u64) -> String {
    if stats >= 1_000_000_000_000 {
        format!("{:.2}t", stats as f64 / 1e12)
    } else if stats >= 1_000_000_000 {
        format!("{:.2}b", stats as f64 / 1e9)
    } else if stats >= 1_000_000 {
        format!("{:.2}m", stats as f64 / 1e6)
    } else if stats >= 1_000 {
        format!("{:.2}k", stats as f64 / 1e3)
    } else {
        stats.to_string()
    }
}

fn render_targets_page(
    targets: &[Target],
    total_matches: usize,
    key_connected: bool,
    bounds: &FilterBounds,
) -> String {
    let min_ff_input = if bounds.min_ff == 0.0 {
        String::new()
    } else {
        bounds.min_ff.to_string()
    };
    let max_ff_input = if bounds.max_ff.is_infinite() {
        String::new()
    } else {
        bounds.max_ff.to_string()
    };
    

    let status_banner = if key_connected {
        "<span>Updater Active</span>"
    } else {
        "<span>No API Key Connected</span> (<a href='/'>Connect Key</a>)"
    };

    let mut rows = String::with_capacity(targets.len() * 180);
    for t in targets {
        let attack_url = format!(
            concat!("https://", "www.torn.com/page.php?sid=attack&user2ID={}"),
            t.id
        );
        rows.push_str(&format!(
            "<tr>
                <td>{} [{}]</td>
                <td>{}</td>
                <td>{:.2}</td>
                <td>{}</td>
                <td><a href='{}' target='_blank'>Attack</a></td>
            </tr>",
            t.name,
            t.id,
            t.level,
            t.estimated_ff,
            format_compact_stats(t.estimated_stats),
            attack_url
        ));
    }

    // returns html for site
    format!(
        r#"<!DOCTYPE html>
        <html lang="en">
        <head>
            <meta charset="UTF-8">
            <title>Target List</title>
        </head>
        <body>
            <h2>{status_banner}</h2>
            <h2>Showing {count} Random Targets (out of {total_matches} matching)</h2>
            <form action="/targets" method="GET">
                <label>Min FF: <input type="number" step="0.01" name="min_ff" value="{min_ff_input}" placeholder="ex. 2.00"></label>
                <label>Max FF: <input type="number" step="0.01" name="max_ff" value="{max_ff_input}" placeholder="ex. 3.00"></label>
                <label>Min Stats: 
                    <input type="text" name="min_stats" value="{min_stats_val}" 
                        pattern="[0-9]+(\.[0-9]+)?\s*[kKmMbBtT]?" 
                        title="Enter a positive number with optional k, m, b, or t suffix (ex. 500m, 1.5b)" 
                        placeholder="e.g. 500m or 1.5b">
                </label>
                <label>Max Stats: 
                    <input type="text" name="max_stats" value="{max_stats_val}" 
                        pattern="[0-9]+(\.[0-9]+)?\s*[kKmMbBtT]?" 
                        title="Enter a positive number with optional k, m, b, or t suffix (ex. 500m, 1.5b)" 
                        placeholder="e.g. 20b">
                </label>
                <button type="submit">Filter</button>
                <a href="/targets">Reset</a>
            </form>
            <table>
                <thead>
                    <tr>
                        <th>Player [ID]</th>
                        <th>Level</th>
                        <th>Estimated FF</th>
                        <th>Expected Stats</th>
                        <th>Action</th>
                    </tr>
                </thead>
                <tbody>
                    {rows}
                </tbody>
            </table>
        </body>
        </html>"#,
        min_stats_val = bounds.min_stats_raw.replace(['"', '\'', '<', '>'], ""),
        max_stats_val = bounds.max_stats_raw.replace(['"', '\'', '<', '>'], ""),
        count = targets.len()
    )
}