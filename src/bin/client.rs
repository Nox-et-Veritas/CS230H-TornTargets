
use std::io::{Read, Write};
use std::net::TcpStream;

const SERVER_ADDRESS: &str = "127.0.0.1:8888";

fn send_request(request: &str) -> String {
    let mut stream = TcpStream::connect(SERVER_ADDRESS)
        .expect("Failed to connect to server");

    stream
        .write_all(request.as_bytes())
        .expect("Failed to write HTTP request");

    let mut response = String::new();

    stream
        .read_to_string(&mut response)
        .expect("Failed to read HTTP response from server stream");

    response
}

fn main() {
    println!("[LOG] Testing server at {}\n", SERVER_ADDRESS);

    // https://developer.mozilla.org/en-US/docs/Web/HTTP/Reference/Methods/POST
    //
    // POST /test HTTP/1.1
    // Host: example.com
    // Content-Type: application/x-www-form-urlencoded
    // Content-Length: 27
    // 
    // field1=value1&field2=value2

    // test that submitting some 16-character string gets into the server
    let valid_body = "api_key=TestKey123456789";
    let valid_req = format!(
        "POST /submit HTTP/1.1\r\n\
         Host: {SERVER_ADDRESS}\r\n\
         Content-Type: application/x-www-form-urlencoded\r\n\
         Content-Length: {}\r\n\
         Connection: close\r\n\r\n\
         {}",
        valid_body.len(),
        valid_body
    );
    
    let valid_res = send_request(&valid_req);
    let valid_status = valid_res.lines().next().unwrap_or("");
    println!("[LOG] Sent: \n{valid_req}");
    println!("[LOG] Result for POST /submit (valid 16-char key): {valid_status}");
    
    assert!(
        valid_status.contains("303 See Other"),
        "Expected 303 redirect after valid key submission, got: {valid_status}"
    );

    println!("\n[LOG] Client test passed!");
}