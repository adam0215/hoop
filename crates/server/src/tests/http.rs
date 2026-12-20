use super::*;
use std::{
    io::{Read, Write},
    net::TcpStream,
};

fn exchange(server: &TcpListener, message: &str, auth: Option<&str>) -> io::Result<String> {
    let mut socket = TcpStream::connect(server.local_addr()?)?;
    socket.set_read_timeout(Some(Duration::from_secs(3)))?;
    socket.write_all(message.as_bytes())?;
    let (req, _) = server.accept()?;
    transport::serve(
        req,
        auth,
        Duration::from_millis(100),
        &drop,
        &Renderer::default(),
    )?;
    let mut out = String::new();
    // macOS may reset a socket with unread request bytes after the complete
    // rejection has arrived. A zero-length response ends at the header boundary.
    if let Err(error) = socket.read_to_string(&mut out)
        && !(error.kind() == io::ErrorKind::ConnectionReset
            && out.starts_with("HTTP/1.1 431 ")
            && out.ends_with("\r\nContent-Length: 0\r\n\r\n"))
    {
        return Err(error);
    }
    Ok(out)
}

#[test]
fn real_streamable_http_handshake_and_guards() -> io::Result<()> {
    let server = TcpListener::bind("127.0.0.1:0")?;
    let exchange = |extra: &str, body: Value| -> io::Result<String> {
        exchange(
            &server,
            &format!(
                "POST /mcp HTTP/1.1\r\nHost: {ADDRESS}\r\nConnection: close\r\nContent-Type: application/json\r\n{extra}Content-Length: {}\r\n\r\n{body}",
                body.to_string().len()
            ),
            Some("Bearer test"),
        )
    };
    let init = json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18"}});
    assert!(exchange("Origin: https://example.org\r\n", init.clone())?.contains("403"));
    assert!(exchange("", init.clone())?.contains("401"));
    let auth = "Authorization: Bearer test\r\n";
    let ok = exchange(auth, init)?;
    assert!(ok.contains("application/json") && ok.contains("2025-06-18"));
    assert!(
        exchange(
            auth,
            json!({"jsonrpc":"2.0","method":"notifications/initialized"})
        )?
        .contains("202")
    );
    let tools = exchange(auth, json!({"jsonrpc":"2.0","id":2,"method":"tools/list"}))?;
    assert!(tools.contains("get_annotated_frame"));
    assert!(tools.contains("open_project"));
    Ok(())
}

#[test]
fn upload_limits_and_timeout_leave_worker_ready_for_ping() -> io::Result<()> {
    let server = TcpListener::bind("127.0.0.1:0")?;
    let post = |framing: &str| {
        exchange(
            &server,
            &format!(
                "POST /mcp HTTP/1.1\r\nHost: {ADDRESS}\r\nContent-Type: application/json; charset=utf-8\r\n{framing}"
            ),
            None,
        )
    };
    // Keep the client open. No rejection should drain the advertised body.
    assert!(post(&format!("Content-Length: {}\r\n\r\n", LIMIT + 1))?.starts_with("HTTP/1.1 413"));
    let chunked = "Transfer-Encoding: chunked\r\n\r\n";
    assert!(post(&format!("{chunked}1\r\nx\r\n{LIMIT:x}\r\n"))?.starts_with("HTTP/1.1 413"));
    assert!(post(&format!("Content-Length: 1\r\n{chunked}"))?.starts_with("HTTP/1.1 400"));
    assert!(post(&format!("X-Extra: {}", "x".repeat(16 * 1024)))?.starts_with("HTTP/1.1 431"));
    assert!(post("Content-Length: 10\r\n\r\n{")?.starts_with("HTTP/1.1 408"));
    assert!(post("X-Part: ")?.starts_with("HTTP/1.1 408"));

    let ping = r#""jsonrpc":"2.0","id":9,"method":"ping"}"#;
    let reply = post(&format!(
        "Expect: 100-continue\r\n{chunked}1\r\n{{\r\n{:x}\r\n{ping}\r\n0\r\n\r\n",
        ping.len()
    ))?;
    assert!(reply.starts_with("HTTP/1.1 100 Continue\r\n\r\nHTTP/1.1 200"));
    assert!(reply.contains(r#""id":9"#) && reply.contains(r#""result":{}"#));
    Ok(())
}
