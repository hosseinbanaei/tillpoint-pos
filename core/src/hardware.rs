use crate::error::{Error, Result, invalid};
use crate::receipt::{drawer_pulse, escpos};
use crate::util::{get_setting, now};
use rusqlite::{Connection, params};
use serde::Serialize;
use std::fs::OpenOptions;
use std::io::Write;
use std::net::{TcpStream, ToSocketAddrs};
use std::time::Duration;

/// Where receipts and drawer pulses go.
#[derive(Debug, Clone, PartialEq)]
pub enum Printer {
    /// Virtual printer: output is stored and shown in the app. No hardware involved.
    Simulated,
    /// A device node or shared printer path opened for raw writes
    /// (Linux: /dev/usb/lp0; Windows: \\localhost\ShareName or LPT1).
    Device(String),
    /// Raw TCP printing (port 9100 by default), e.g. network thermal printers.
    Network(String),
}

#[derive(Debug, Serialize)]
pub struct Status {
    pub kind: String,
    pub target: String,
    pub simulated: bool,
    /// True only when a real check just succeeded (device writable / TCP connect).
    pub reachable: bool,
    pub detail: String,
}

impl Printer {
    pub fn from_settings(conn: &Connection) -> Result<Printer> {
        let target = get_setting(conn, "printer_target")?;
        Ok(match get_setting(conn, "printer_kind")?.as_str() {
            "device" if !target.is_empty() => Printer::Device(target),
            "network" if !target.is_empty() => Printer::Network(with_port(&target)),
            "simulated" | "" => Printer::Simulated,
            other => return invalid(format!("printer '{other}' needs a target (path or host:port)")),
        })
    }

    fn write(&self, data: &[u8]) -> Result<()> {
        match self {
            Printer::Simulated => Ok(()),
            Printer::Device(path) => {
                let mut f = OpenOptions::new()
                    .write(true)
                    .open(path)
                    .map_err(|e| Error::Hardware(format!("cannot open printer {path}: {e}")))?;
                f.write_all(data)
                    .and_then(|_| f.flush())
                    .map_err(|e| Error::Hardware(format!("printer write failed: {e}")))
            }
            Printer::Network(addr) => {
                let mut s = connect(addr)?;
                s.write_all(data)
                    .and_then(|_| s.flush())
                    .map_err(|e| Error::Hardware(format!("printer write failed: {e}")))
            }
        }
    }

    pub fn status(&self) -> Status {
        let (kind, target) = match self {
            Printer::Simulated => ("simulated", String::new()),
            Printer::Device(p) => ("device", p.clone()),
            Printer::Network(a) => ("network", a.clone()),
        };
        let (reachable, detail) = match self {
            Printer::Simulated => {
                (false, "Virtual printer: receipts are shown on screen. No physical device is connected.".to_string())
            }
            Printer::Device(p) => match OpenOptions::new().write(true).open(p) {
                Ok(_) => (true, "Device is writable. Paper and power state cannot be read from here.".into()),
                Err(e) => (false, format!("Cannot open {p}: {e}")),
            },
            Printer::Network(a) => match connect(a) {
                Ok(_) => (true, "TCP connection accepted. Paper and power state cannot be read from here.".into()),
                Err(e) => (false, e.to_string()),
            },
        };
        Status { kind: kind.into(), target, simulated: *self == Printer::Simulated, reachable, detail }
    }
}

fn with_port(t: &str) -> String {
    if t.contains(':') { t.to_string() } else { format!("{t}:9100") }
}

fn connect(addr: &str) -> Result<TcpStream> {
    let sock = addr
        .to_socket_addrs()
        .map_err(|e| Error::Hardware(format!("bad printer address {addr}: {e}")))?
        .next()
        .ok_or_else(|| Error::Hardware(format!("no address for {addr}")))?;
    let s = TcpStream::connect_timeout(&sock, Duration::from_secs(3))
        .map_err(|e| Error::Hardware(format!("cannot reach printer {addr}: {e}")))?;
    s.set_write_timeout(Some(Duration::from_secs(5))).ok();
    Ok(s)
}

pub fn print_receipt(conn: &Connection, kind: &str, text: &str, kick_drawer: bool) -> Result<()> {
    let printer = Printer::from_settings(conn)?;
    if printer == Printer::Simulated {
        let content = if kick_drawer { format!("[cash drawer opens]\n{text}") } else { text.to_string() };
        conn.execute(
            "INSERT INTO simulated_prints(kind, content, created_at) VALUES (?,?,?)",
            params![kind, content, now()],
        )?;
        conn.execute(
            "DELETE FROM simulated_prints WHERE id NOT IN (SELECT id FROM simulated_prints ORDER BY id DESC LIMIT 50)",
            [],
        )?;
        return Ok(());
    }
    printer.write(&escpos(text, kick_drawer))
}

pub fn open_drawer(conn: &Connection) -> Result<()> {
    let printer = Printer::from_settings(conn)?;
    if printer == Printer::Simulated {
        conn.execute(
            "INSERT INTO simulated_prints(kind, content, created_at) VALUES ('drawer','[cash drawer opens]',?)",
            [now()],
        )?;
        return Ok(());
    }
    printer.write(&drawer_pulse())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::open_memory;
    use crate::util::set_setting;
    use std::io::Read;

    #[test]
    fn simulated_printer_stores_output_and_never_claims_hardware() {
        let conn = open_memory().unwrap();
        print_receipt(&conn, "receipt", "hello", true).unwrap();
        let n: i64 = conn
            .query_row("SELECT count(*) FROM simulated_prints WHERE content LIKE '%hello%'", [], |r| r.get(0))
            .unwrap();
        assert_eq!(n, 1);
        let s = Printer::Simulated.status();
        assert!(s.simulated && !s.reachable);
    }

    #[test]
    fn device_printer_writes_escpos_and_reports_missing_device() {
        let conn = open_memory().unwrap();
        let path = std::env::temp_dir().join(format!("tillpoint-lp-{}", std::process::id()));
        std::fs::write(&path, b"").unwrap();
        set_setting(&conn, "printer_kind", "device").unwrap();
        set_setting(&conn, "printer_target", path.to_str().unwrap()).unwrap();
        print_receipt(&conn, "receipt", "abc", false).unwrap();
        let mut bytes = Vec::new();
        std::fs::File::open(&path).unwrap().read_to_end(&mut bytes).unwrap();
        assert!(bytes.starts_with(&[0x1b, b'@']) && bytes.windows(3).any(|w| w == b"abc"));
        std::fs::remove_file(&path).unwrap();
        assert!(!Printer::from_settings(&conn).unwrap().status().reachable);
        assert_eq!(print_receipt(&conn, "receipt", "x", false).unwrap_err().code(), "hardware");
    }

    #[test]
    fn network_printer_sends_bytes() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap().to_string();
        let t = std::thread::spawn(move || {
            let (mut s, _) = listener.accept().unwrap();
            let mut buf = Vec::new();
            s.read_to_end(&mut buf).unwrap();
            buf
        });
        Printer::Network(addr).write(&escpos("net", false)).unwrap();
        assert!(t.join().unwrap().windows(3).any(|w| w == b"net"));
    }
}
