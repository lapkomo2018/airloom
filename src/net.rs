use crate::audio::Feed;
use anyhow::{Result, bail, ensure};
use ipconfig::{IfType, OperStatus};
use std::{
    collections::VecDeque,
    io::{self, Read, Write},
    net::{Ipv4Addr, Shutdown, SocketAddr, SocketAddrV4, TcpListener, TcpStream},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
    thread,
    time::{Duration, Instant},
};
use tungstenite::{
    Message, WebSocket, accept_hdr_with_config,
    handshake::server::{Request, Response},
    protocol::WebSocketConfig,
};

pub const PAGE: &str = include_str!(concat!(env!("OUT_DIR"), "/receiver.html"));
const WAIT: &str = "Waiting for a listener";
pub struct Link {
    pub ip: Ipv4Addr,
    mask: u32,
    pub name: String,
    priority: u32,
}
impl Link {
    fn allows(&self, ip: Ipv4Addr) -> bool {
        (ip.is_private() || self.ip.is_loopback() && ip.is_loopback())
            && u32::from(ip) & self.mask == u32::from(self.ip) & self.mask
    }
}
pub fn links() -> Result<Vec<Link>> {
    let mut links = vec![];
    for a in ipconfig::get_adapters()? {
        if a.oper_status() != OperStatus::IfOperStatusUp
            || !matches!(a.if_type(), IfType::EthernetCsmacd | IfType::Ieee80211)
        {
            continue;
        }
        for addr in a.ip_addresses() {
            let std::net::IpAddr::V4(ip) = *addr else {
                continue;
            };
            if !ip.is_private() {
                continue;
            }
            let mask = a
                .prefixes()
                .iter()
                .filter_map(|&(p, bits)| {
                    let std::net::IpAddr::V4(p) = p else {
                        return None;
                    };
                    if !(1..32).contains(&bits) {
                        return None;
                    }
                    let mask = u32::MAX << (32 - bits);
                    (u32::from(ip) & mask == u32::from(p) & mask).then_some(mask)
                })
                .max();
            if let Some(mask) = mask {
                links.push(Link {
                    ip,
                    mask,
                    name: format!("{}  ·  {ip}", a.friendly_name()),
                    priority: if a.gateways().iter().any(|g| g.is_ipv4()) {
                        a.ipv4_metric()
                    } else {
                        u32::MAX
                    },
                });
            }
        }
    }
    links.sort_by_key(|l| l.priority);
    Ok(links)
}

type Source = Box<dyn Fn() -> Result<Feed> + Send + Sync>;
struct State {
    code: String,
    host: String,
    stopped: AtomicBool,
    active: Mutex<Option<TcpStream>>,
    status: Mutex<String>,
    guesses: Mutex<VecDeque<Instant>>,
    source: Source,
    page: &'static str,
}
pub struct Session(Arc<State>);
impl Session {
    pub fn code(&self) -> &str {
        &self.0.code
    }
    pub fn url(&self) -> String {
        format!("http://{}", self.0.host)
    }
    pub fn status(&self) -> String {
        self.0.status.lock().expect("status").clone()
    }
    pub fn start(link: &Link, source: Source) -> Result<Self> {
        Self::bind(link, 8766, source, PAGE)
    }
    fn bind(link: &Link, port: u16, source: Source, page: &'static str) -> Result<Self> {
        let listener = TcpListener::bind((link.ip, port)).or_else(|e| match e.kind() {
            io::ErrorKind::AddrInUse | io::ErrorKind::PermissionDenied => {
                TcpListener::bind((link.ip, 0))
            }
            _ => Err(e),
        })?;
        listener.set_nonblocking(true)?;
        let s = Arc::new(State {
            code: format!("{:08}", rand::random_range(0..100_000_000u32)),
            host: listener.local_addr()?.to_string(),
            stopped: AtomicBool::new(false),
            active: Mutex::new(None),
            status: Mutex::new(WAIT.into()),
            guesses: Mutex::new(VecDeque::new()),
            source,
            page,
        });
        let worker = s.clone();
        let filter = Link {
            ip: link.ip,
            mask: link.mask,
            name: String::new(),
            priority: 0,
        };
        thread::Builder::new()
            .name("listener".into())
            .spawn(move || {
                let pending = Arc::new(AtomicUsize::new(0));
                while !worker.stopped.load(Ordering::Acquire) {
                    match listener.accept() {
                        Ok((stream, SocketAddr::V4(peer)))
                            if filter.allows(*peer.ip())
                                && pending.load(Ordering::Relaxed) < 12 =>
                        {
                            let session = worker.clone();
                            let count = pending.clone();
                            count.fetch_add(1, Ordering::Relaxed);
                            thread::spawn(move || {
                                let _ = handle(stream, peer, &session);
                                count.fetch_sub(1, Ordering::Relaxed);
                            });
                        }
                        Ok(_) => (),
                        Err(e) if e.kind() == io::ErrorKind::WouldBlock => {
                            thread::sleep(Duration::from_millis(20))
                        }
                        Err(_) => {
                            worker.status("Network unavailable. Restart sharing.");
                            break;
                        }
                    }
                }
            })?;
        Ok(Self(s))
    }
}
impl Drop for Session {
    fn drop(&mut self) {
        self.0.stopped.store(true, Ordering::Release);
        if let Some(stream) = self.0.active.lock().expect("connection").as_ref() {
            let _ = stream.shutdown(Shutdown::Both);
        }
    }
}
impl State {
    fn status(&self, text: &str) {
        *self.status.lock().expect("status") = text.to_owned();
    }
    fn pair(&self, code: &str, stream: &TcpStream) -> Result<Option<&'static str>> {
        let mut guesses = self.guesses.lock().expect("attempts");
        guesses.retain(|time| time.elapsed() < Duration::from_secs(30));
        if guesses.len() >= 5 {
            return Ok(Some("limit"));
        }
        if code != self.code {
            guesses.push_back(Instant::now());
            return Ok(Some("wrong"));
        }
        let mut slot = self.active.lock().expect("connection");
        if self.stopped.load(Ordering::Acquire) {
            return Ok(Some("stop"));
        }
        if slot.is_some() {
            return Ok(Some("busy"));
        }
        *slot = Some(stream.try_clone()?);
        Ok(None)
    }
}
fn handle(mut conn: TcpStream, peer: SocketAddrV4, s: &State) -> Result<()> {
    conn.set_nonblocking(false)?;
    conn.set_nodelay(true)?;
    conn.set_read_timeout(Some(Duration::from_secs(3)))?;
    conn.set_write_timeout(Some(Duration::from_millis(600)))?;
    let mut head = [0u8; 8192];
    let start = Instant::now();
    let n = loop {
        ensure!(start.elapsed() < Duration::from_secs(4));
        let n = conn.peek(&mut head)?;
        ensure!(n > 0 && n < head.len());
        if head[..n].windows(4).any(|w| w == b"\r\n\r\n") {
            break n;
        }
        thread::sleep(Duration::from_millis(5));
    };
    ensure!(!s.stopped.load(Ordering::Acquire));
    let text = std::str::from_utf8(&head[..n])?;
    let mut headers = text.lines();
    let request = headers.next().unwrap_or_default();
    let host = headers.take_while(|line| !line.is_empty()).find_map(|h| {
        let (k, v) = h.split_once(':')?;
        k.eq_ignore_ascii_case("Host").then_some(v.trim())
    });
    if host != Some(&s.host) || !matches!(request, "GET / HTTP/1.1" | "GET /stream HTTP/1.1") {
        conn.read_exact(&mut head[..n])?;
        conn.write_all(
            b"HTTP/1.1 403 Forbidden\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
        )?;
        return Ok(());
    }
    if request == "GET / HTTP/1.1" {
        conn.read_exact(&mut head[..n])?;
        write!(
            conn,
            "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nCache-Control: no-store\r\nContent-Security-Policy: default-src 'none'; script-src 'unsafe-inline'; style-src 'unsafe-inline'; img-src data:; connect-src ws://{}; frame-ancestors 'none'; base-uri 'none'; form-action 'none'\r\nReferrer-Policy: no-referrer\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{}",
            s.host,
            s.page.len(),
            s.page
        )?;
        return Ok(());
    }
    let config = WebSocketConfig::default()
        .read_buffer_size(2048)
        .write_buffer_size(0)
        .max_write_buffer_size(65536)
        .max_message_size(Some(64))
        .max_frame_size(Some(128));
    let origin = format!("http://{}", s.host);
    #[allow(clippy::result_large_err)]
    let mut ws = accept_hdr_with_config(
        conn,
        move |req: &Request, res: Response| {
            if req
                .headers()
                .get("origin")
                .is_some_and(|v| v == origin.as_str())
                && req.uri().path() == "/stream"
            {
                Ok(res)
            } else {
                Err(tungstenite::http::Response::builder()
                    .status(403)
                    .body(None)
                    .expect("valid status"))
            }
        },
        Some(config),
    )?;
    let Message::Text(code) = ws.read()? else {
        bail!("Missing code")
    };
    if let Some(error) = s.pair(&code, ws.get_ref())? {
        ws.send(Message::text(error))?;
        return Ok(());
    }
    let result = serve(&mut ws, s, peer);
    if let Err(e) = &result {
        if e.downcast_ref::<DeviceError>().is_some() {
            s.status("Check the output and restart sharing.");
            let _ = ws.send(Message::text("device"));
        } else {
            s.status(WAIT)
        }
    } else {
        s.status(WAIT)
    }
    *s.active.lock().expect("connection") = None;
    result
}

#[derive(Debug)]
struct DeviceError;
impl std::fmt::Display for DeviceError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Audio output unavailable")
    }
}
impl std::error::Error for DeviceError {}

fn transmit(ws: &mut WebSocket<TcpStream>, message: Message) -> Result<()> {
    let start = Instant::now();
    let mut result = ws.send(message);
    // A partial WebSocket frame must finish before newer audio can replace it.
    while matches!(&result, Err(tungstenite::Error::Io(e)) if e.kind()==io::ErrorKind::WouldBlock)
        && start.elapsed() < Duration::from_millis(300)
    {
        thread::sleep(Duration::from_millis(2));
        result = ws.flush();
    }
    Ok(result?)
}

fn serve(ws: &mut WebSocket<TcpStream>, s: &State, peer: SocketAddrV4) -> Result<()> {
    s.status("Opening audio output…");
    let feed = (s.source)().map_err(|_| DeviceError)?;
    ws.send(Message::text(format!("f32 {}", feed.rate)))?;
    socket2::SockRef::from(ws.get_ref()).set_send_buffer_size(32768)?;
    ws.get_ref().set_nonblocking(true)?;
    s.status(&format!("Connected  ·  {}  ·  {} Hz", peer.ip(), feed.rate));
    let mut ping = Instant::now();
    let mut pong = ping;
    while !s.stopped.load(Ordering::Acquire) && pong.elapsed() < Duration::from_secs(6) {
        match ws.read() {
            Ok(Message::Pong(_)) => pong = Instant::now(),
            Ok(Message::Ping(_)) => ws.flush()?,
            Err(tungstenite::Error::Io(e)) if e.kind() == io::ErrorKind::WouldBlock => (),
            _ => break,
        }
        if ping.elapsed() >= Duration::from_secs(2) {
            transmit(ws, Message::Ping(Default::default()))?;
            ping = Instant::now();
        }
        if feed.failed.load(Ordering::Acquire) {
            return Err(DeviceError.into());
        }
        match feed.packets.recv_timeout(Duration::from_millis(30)) {
            Ok(block) if block.created.elapsed() < Duration::from_millis(35) => {
                transmit(ws, Message::binary(block.bytes))?;
            }
            Err(crossbeam_channel::RecvTimeoutError::Disconnected) => {
                return Err(DeviceError.into());
            }
            _ => (),
        }
    }
    Ok(())
}
#[cfg(test)]
mod tests;
