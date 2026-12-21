//! Exercise the CLI against a local stand-in for the desktop session.
use serde_json::{Value, json};
use std::{
    io::{BufRead, BufReader, ErrorKind, Read, Write},
    net::{TcpListener, TcpStream},
    process::{Command, Output, Stdio},
    thread,
    time::{Duration, Instant},
};

const TOKEN: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

fn respond(stream: &mut TcpStream, (expected, reply): &(Value, Value)) {
    stream.set_nonblocking(false).unwrap();
    let timeout = Some(Duration::from_secs(3));
    stream.set_read_timeout(timeout).unwrap();
    stream.set_write_timeout(timeout).unwrap();
    let mut reader = BufReader::new(&*stream);
    let mut lines = (&mut reader).lines().map(Result::unwrap);
    assert_eq!(lines.next().as_deref(), Some("POST /session HTTP/1.0"));
    let headers: Vec<_> = lines.take_while(|s| !s.is_empty()).collect();
    assert!(headers.contains(&format!("Authorization: Bearer {TOKEN}")));
    let size: usize = headers
        .iter()
        .find_map(|s| s.strip_prefix("Content-Length: "))
        .unwrap()
        .parse()
        .unwrap();
    assert!(size <= 4096);
    let mut body = vec![0; size];
    reader.read_exact(&mut body).unwrap();
    assert_eq!(&serde_json::from_slice::<Value>(&body).unwrap(), expected);
    let body = reply.to_string();
    write!(
        stream,
        "HTTP/1.0 200 OK\r\nContent-Length: {}\r\n\r\n{body}",
        body.len()
    )
    .unwrap();
}

fn run(
    args: &[&str],
    input: &str,
    invalid: Option<(&str, &str)>,
    exchanges: &[(Value, Value)],
) -> Output {
    let server = TcpListener::bind("127.0.0.1:0").unwrap();
    server.set_nonblocking(true).unwrap();
    let local = server.local_addr().unwrap().to_string();
    let (address, token) = invalid.unwrap_or((&local, TOKEN));
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("agent.json");
    std::fs::write(&file, json!({"address":address,"token":token}).to_string()).unwrap();
    let mut child = Command::new(env!("CARGO_BIN_EXE_pcb"))
        .arg("design")
        .args(args)
        .arg("--attach")
        .arg(file)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(input.as_bytes())
        .unwrap();
    let mut pending = exchanges.iter();
    let deadline = Instant::now() + Duration::from_secs(10);
    while child.try_wait().unwrap().is_none() {
        if Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            panic!("CLI did not exit");
        }
        match server.accept() {
            Ok((mut stream, _)) => {
                respond(&mut stream, pending.next().expect("unexpected request"));
            }
            Err(e) if e.kind() == ErrorKind::WouldBlock => thread::sleep(Duration::from_millis(5)),
            Err(e) => panic!("{e}"),
        }
    }
    let output = child.wait_with_output().unwrap();
    assert_eq!(pending.len(), 0, "{output:?}");
    output
}

#[test]
fn single_method_forwards_native_parameters_and_prints_only_the_result() {
    let params = json!({"document_id":"板一","expected_revision":7,"net":"VCC"});
    let result = json!({"revision":7,"segment_count":12});
    let output = run(
        &["board.width_review", "--params", &params.to_string()],
        "",
        None,
        &[(
            json!({"method":"board.width_review","params":params}),
            json!({"result":result}),
        )],
    );
    assert!(output.status.success(), "{output:?}");
    assert_eq!(
        serde_json::from_slice::<Value>(&output.stdout).unwrap(),
        result
    );
}

#[test]
fn batch_preserves_each_reply_and_continues_after_a_desktop_error() {
    let exchanges = [
        (
            json!({"method":"workspace.get","params":{}}),
            json!({"result":{"active":"A"}}),
        ),
        (
            json!({"method":"document.get","params":{"document_id":"B"}}),
            json!({"error":"missing B"}),
        ),
        (
            json!({"method":"document.get","params":{"document_id":"A"}}),
            json!({"result":{"id":"A"}}),
        ),
    ];
    let input = format!(
        "{{\"method\":\"workspace.get\"}}\n{}\n{}\n",
        exchanges[1].0, exchanges[2].0
    );
    let output = run(&["--batch"], &input, None, &exchanges);
    assert!(output.status.success(), "{output:?}");
    let replies: Vec<Value> = std::str::from_utf8(&output.stdout)
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    assert_eq!(replies, exchanges.map(|(_, reply)| reply));
}

#[test]
fn attach_rejects_open_and_invalid_connection_files() {
    let output = run(&["--open", "board.PcbDoc"], "", None, &[]);
    let message = String::from_utf8(output.stderr).unwrap();
    assert!(!output.status.success() && message.contains("--open") && message.contains("--attach"));
    for (address, token, reason) in [
        ("192.0.2.1:12345", TOKEN, "address"),
        ("127.0.0.1:0", TOKEN, "address"),
        ("127.0.0.1:12345", "abc", "token"),
        ("127.0.0.1:12345", &"g".repeat(64), "token"),
    ] {
        let output = run(&["workspace.get"], "", Some((address, token)), &[]);
        assert!(!output.status.success());
        let message = String::from_utf8(output.stderr).unwrap();
        assert!(message.contains(reason), "{message}");
    }
}

#[test]
fn private_and_local_only_commands_do_not_send_their_payload_to_desktop() {
    for method in [
        "document.save",
        "preferences.set",
        "agent.approve",
        "board.export",
    ] {
        let output = run(
            &[method, "--params", r#"{"path":"private.json"}"#],
            "",
            None,
            &[],
        );
        assert!(!output.status.success());
        assert!(String::from_utf8_lossy(&output.stderr).contains("--attach"));
    }
}

#[test]
fn attached_render_uses_a_revision_checked_snapshot_and_keeps_local_paths_local() {
    let dir = tempfile::tempdir().unwrap();
    let image = dir.path().join("pcb.png");
    let p = json!({"path":image,"document_id":"A","expected_revision":3});
    let doc = json!({"id":"A","revision":3,"kind":"pcb","data":{"objects":[
        {"id":"board","type":"outline","x":0,"y":0,"w":2_000_000,"h":1_500_000}
    ]}});
    let output = run(
        &["render.2d", "--params", &p.to_string()],
        "",
        None,
        &[(
            json!({"method":"document.get","params":{"document_id":"A","expected_revision":3}}),
            json!({"result":doc}),
        )],
    );
    assert!(output.status.success(), "{output:?}");
    assert!(std::fs::read(image).unwrap().starts_with(b"\x89PNG"));
}
