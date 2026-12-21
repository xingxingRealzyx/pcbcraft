//! Bearer-authenticated loopback transport for the running desktop instance.
use serde_json::{Value, json};
use std::{
    fs,
    io::{Read, Write},
    net::{SocketAddr, TcpStream},
    path::Path,
    time::Duration,
};
#[derive(Debug)]
pub struct Connection {
    addr: SocketAddr,
    token: String,
}
impl Connection {
    pub fn load(path: &Path) -> Result<Self, String> {
        let data: Value = serde_json::from_slice(
            &fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?,
        )
        .map_err(|e| e.to_string())?;
        let addr: SocketAddr = data["address"]
            .as_str()
            .ok_or("missing address")?
            .parse()
            .map_err(|_| "invalid address")?;
        if !addr.ip().is_loopback() || addr.port() == 0 {
            return Err("desktop address must be a loopback address with a port".into());
        }
        let token = data["token"]
            .as_str()
            .filter(|s| s.len() == 64 && s.bytes().all(|v| v.is_ascii_hexdigit()))
            .ok_or("invalid token")?
            .to_owned();
        Ok(Self { addr, token })
    }
    pub fn request(&self, method: &str, params: &Value) -> Result<Value, String> {
        if !params.is_object() {
            return Err("params must be a JSON object".into());
        }
        let body = json!({"method":method,"params":params}).to_string();
        let mut s = TcpStream::connect_timeout(&self.addr, Duration::from_secs(3))
            .map_err(|e| format!("cannot connect to desktop at {}: {e}", self.addr))?;
        s.set_write_timeout(Some(Duration::from_secs(5)))
            .map_err(|e| e.to_string())?;
        s.set_read_timeout(Some(Duration::from_secs(45)))
            .map_err(|e| e.to_string())?;
        write!(
            s,
            "POST /session HTTP/1.0\r\nHost: {}\r\nAuthorization: Bearer {}\r\n\
             Content-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            self.addr, self.token, body.len()
        )
        .map_err(|e| e.to_string())?;
        let mut bytes = Vec::new();
        s.read_to_end(&mut bytes).map_err(|e| e.to_string())?;
        let start = bytes
            .windows(4)
            .position(|v| v == b"\r\n\r\n")
            .ok_or("invalid HTTP response")?
            + 4;
        if !bytes.starts_with(b"HTTP/1.0 200 ") && !bytes.starts_with(b"HTTP/1.1 200 ") {
            return Err("desktop returned an unsuccessful HTTP status".into());
        }
        let mut r: Value = serde_json::from_slice(&bytes[start..]).map_err(|e| e.to_string())?;
        r.get_mut("result").map(Value::take).ok_or_else(|| {
            r["error"]
                .as_str()
                .unwrap_or("desktop request failed")
                .to_owned()
        })
    }
}
