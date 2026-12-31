use super::*;
use crate::audio::Block;
use tungstenite::client::IntoClientRequest;

fn local() -> Link {
    Link {
        ip: Ipv4Addr::LOCALHOST,
        mask: u32::MAX,
        name: "local".into(),
        priority: 0,
    }
}
fn fake() -> Result<Feed> {
    let (tx, rx) = crossbeam_channel::bounded(3);
    thread::spawn(move || {
        let clock = Instant::now();
        let mut frame = 0u32;
        loop {
            let mut bytes = vec![0; 3848];
            bytes[..4].copy_from_slice(&(clock.elapsed().as_millis() as u32).to_le_bytes());
            bytes[4..8].copy_from_slice(&frame.to_le_bytes());
            bytes[8..12].copy_from_slice(&0.125f32.to_le_bytes());
            bytes[12..16].copy_from_slice(&(-0.125f32).to_le_bytes());
            frame += 480;
            if tx
                .send(Block {
                    created: Instant::now(),
                    bytes,
                })
                .is_err()
            {
                break;
            }
            thread::sleep(Duration::from_millis(10));
        }
    });
    Ok(Feed {
        rate: 48000,
        packets: rx,
        failed: Arc::new(AtomicBool::new(false)),
        _stream: None,
    })
}
fn session() -> Result<Session> {
    Session::bind(&local(), 0, Box::new(fake), PAGE)
}
fn connect(s: &Session, origin: &str) -> Result<WebSocket<TcpStream>> {
    let conn = TcpStream::connect(&s.0.host)?;
    conn.set_read_timeout(Some(Duration::from_secs(3)))?;
    let mut req = format!("ws://{}/stream", s.0.host).into_client_request()?;
    req.headers_mut().insert("Origin", origin.parse()?);
    Ok(tungstenite::client(req, conn)?.0)
}
fn login(s: &Session, code: &str) -> Result<(WebSocket<TcpStream>, Message)> {
    let mut ws = connect(s, &s.url())?;
    ws.send(Message::text(code.to_owned()))?;
    let first = ws.read()?;
    Ok((ws, first))
}
#[test]
fn local_only() {
    let link = Link {
        ip: Ipv4Addr::new(10, 42, 1, 1),
        mask: 0xffffff00,
        ..local()
    };
    assert!(link.allows(Ipv4Addr::new(10, 42, 1, 2)));
    assert!(!link.allows(Ipv4Addr::new(10, 42, 2, 2)));
    assert!(!link.allows(Ipv4Addr::new(203, 0, 113, 1)));
}
#[test]
fn page_and_origin() -> Result<()> {
    let s = session()?;
    for host in [&s.0.host, "bad.invalid"] {
        let mut conn = TcpStream::connect(&s.0.host)?;
        conn.set_read_timeout(Some(Duration::from_secs(3)))?;
        write!(conn, "GET / HTTP/1.1\r\nHost: {host}\r\n\r\n")?;
        let mut page = String::new();
        conn.read_to_string(&mut page)?;
        if host == s.0.host {
            assert!(page.starts_with("HTTP/1.1 200"));
            assert!(page.ends_with(PAGE));
            assert!(!page.contains(s.code()));
        } else {
            assert!(page.starts_with("HTTP/1.1 403"))
        }
    }
    assert!(connect(&s, "http://bad.invalid").is_err());
    Ok(())
}
#[test]
fn rate_limit() -> Result<()> {
    let s = session()?;
    for _ in 0..5 {
        assert_eq!(login(&s, "bad")?.1, Message::text("wrong"));
    }
    assert_eq!(login(&s, s.code())?.1, Message::text("limit"));
    assert!(s.0.active.lock().expect("slot").is_none());
    Ok(())
}
#[test]
fn stream_pair_stop() -> Result<()> {
    let s = session()?;
    let (mut ws, m) = login(&s, s.code())?;
    assert_eq!(m, Message::text("f32 48000"));
    assert_eq!(login(&s, s.code())?.1, Message::text("busy"));
    let mut total = 0;
    for _ in 0..6 {
        let msg = ws.read()?.into_data();
        assert_eq!(msg.len(), 3848);
        assert_eq!(&msg[8..12], &0.125f32.to_le_bytes());
        total += 1;
    }
    assert_eq!(total, 6);
    ws.close(None)?;
    for _ in 0..50 {
        if s.0.active.lock().expect("slot").is_none() {
            break;
        }
        thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(s.status(), WAIT);
    let (mut ws, m) = login(&s, s.code())?;
    assert_eq!(m, Message::text("f32 48000"));
    let host = s.0.host.clone();
    drop(s);
    for _ in 0..8 {
        if ws.read().is_err() {
            break;
        }
    }
    assert!(ws.read().is_err());
    thread::sleep(Duration::from_millis(80));
    assert!(TcpStream::connect_timeout(&host.parse()?, Duration::from_millis(120)).is_err());
    Ok(())
}
#[test]
fn loopback_timing() -> Result<()> {
    let (tx, rx) = crossbeam_channel::unbounded();
    let s = Session::bind(
        &local(),
        0,
        Box::new(move || {
            let (packets, receiver) = crossbeam_channel::bounded(3);
            tx.send(packets)?;
            Ok(Feed {
                rate: 48000,
                packets: receiver,
                failed: Arc::new(AtomicBool::new(false)),
                _stream: None,
            })
        }),
        PAGE,
    )?;
    let (mut ws, _) = login(&s, s.code())?;
    let packets = rx.recv_timeout(Duration::from_secs(2))?;
    packets.send(Block {
        created: Instant::now() - Duration::from_secs(1),
        bytes: vec![255; 3848],
    })?;
    let mut sets = [Vec::new(), Vec::new()];
    for i in 0..210 {
        let id = i % 2;
        let mut bytes = vec![0u8; [1924, 3848][id]];
        bytes[4] = i as u8;
        let created = Instant::now();
        packets.send(Block { created, bytes })?;
        let data = ws.read()?.into_data();
        let elapsed = created.elapsed().as_micros();
        assert_eq!(data[4], i as u8);
        if i >= 10 {
            sets[id].push(elapsed)
        }
        thread::sleep(Duration::from_millis(8));
    }
    for (size, mut times) in [1924, 3848].into_iter().zip(sets) {
        times.sort_unstable();
        println!(
            "100 localhost {size} byte packets, queue → WebSocket: median {} us, p95 {} us, max {} us",
            times[49], times[94], times[99]
        );
    }
    Ok(())
}
#[test]
#[ignore = "Synthetic loopback receiver for interactive testing"]
fn fixture() -> Result<()> {
    let s = session()?;
    println!("FIXTURE {} {}", s.url(), s.code());
    thread::sleep(Duration::from_secs(45));
    Ok(())
}
