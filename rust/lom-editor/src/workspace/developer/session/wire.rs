//! One line of JSON per local TCP connection. The permission lifetime matches
//! the editor tab. Never accept a hostname, file name, executable or raw script.
use super::*;
use std::io::{Read, Write};
use std::net::{Ipv4Addr, TcpListener, TcpStream};

const MAX_INPUT: usize = 1024 * 1024;
const MAX_OUTPUT: usize = 4 * 1024 * 1024;
pub(super) struct Transport {
    port: u16,
    token: String,
    incoming: mpsc::Receiver<Call>,
    _lifetime: mpsc::Sender<()>,
}
pub(super) struct Call {
    pub request: Value,
    pub reply: mpsc::SyncSender<Value>,
    pub expires: Instant,
}
fn receive(stream: &mut TcpStream) -> Result<Value> {
    let expires = Instant::now() + Duration::from_secs(3);
    let mut input = Vec::new();
    let mut buf = [0u8; 8192];
    loop {
        let remaining = expires.saturating_duration_since(Instant::now());
        ensure!(!remaining.is_zero(), "timeout");
        stream.set_read_timeout(Some(remaining))?;
        let n = stream.read(&mut buf)?;
        ensure!(n > 0, "missing newline");
        let end = buf[..n].iter().position(|b| *b == b'\n');
        input.extend_from_slice(&buf[..end.unwrap_or(n)]);
        ensure!(input.len() <= MAX_INPUT, "request too large");
        if end.is_some() {
            break;
        }
    }
    Ok(serde_json::from_slice(&input)?)
}
fn serve(
    stream: &mut TcpStream,
    token: &str,
    tx: &mpsc::SyncSender<Call>,
    ctx: &egui::Context,
) -> Result<()> {
    let mut v = receive(stream)?;
    let mut out = if v["token"].as_str() != Some(token) {
        json!({"ok":false,"error":"unauthorized"})
    } else {
        v.as_object_mut()
            .context("invalid request")?
            .remove("token");
        let (reply, rx) = mpsc::sync_channel(1);
        let expires = Instant::now() + Duration::from_secs(5);
        if tx
            .try_send(Call {
                request: v,
                reply,
                expires,
            })
            .is_ok()
        {
            ctx.request_repaint();
            rx.recv_timeout(Duration::from_secs(6))
                .unwrap_or_else(|_| json!({"ok":false,"error":"editor not available"}))
        } else {
            json!({"ok":false,"error":"editor busy"})
        }
    };
    let mut bytes = serde_json::to_vec(&out)?;
    if bytes.len() > MAX_OUTPUT {
        out = json!({"ok":false,"error":"response too large"});
        bytes = serde_json::to_vec(&out)?;
    }
    bytes.push(b'\n');
    stream.set_write_timeout(Some(Duration::from_secs(2)))?;
    stream.write_all(&bytes)?;
    Ok(())
}
impl Transport {
    pub fn start(ctx: &egui::Context) -> Result<Self> {
        let socket = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
        socket.set_nonblocking(true)?;
        let port = socket.local_addr()?.port();
        let token = uuid::Uuid::new_v4().simple().to_string();
        let secret = token.clone();
        let (tx, incoming) = mpsc::sync_channel(1);
        let (lifetime, stop) = mpsc::channel::<()>();
        let ctx = ctx.clone();
        std::thread::Builder::new()
            .name("lom-local".into())
            .spawn(move || {
                while matches!(stop.try_recv(), Err(mpsc::TryRecvError::Empty)) {
                    match socket.accept() {
                        Ok((mut stream, addr)) => {
                            if addr.ip().is_loopback() && stream.set_nonblocking(false).is_ok() {
                                let _ = serve(&mut stream, &secret, &tx, &ctx);
                            }
                        }
                        Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                            if !matches!(
                                stop.recv_timeout(Duration::from_millis(40)),
                                Err(mpsc::RecvTimeoutError::Timeout)
                            ) {
                                break;
                            }
                        }
                        Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                        Err(_) => break,
                    }
                }
                ctx.request_repaint();
            })?;
        Ok(Self {
            port,
            token,
            incoming,
            _lifetime: lifetime,
        })
    }
    pub fn next(&self) -> Result<Option<Call>> {
        match self.incoming.try_recv() {
            Ok(call) => Ok((Instant::now() < call.expires).then_some(call)),
            Err(mpsc::TryRecvError::Empty) => Ok(None),
            Err(mpsc::TryRecvError::Disconnected) => anyhow::bail!("本地接口已停止"),
        }
    }
    pub fn port(&self) -> u16 {
        self.port
    }
    pub fn config(&self) -> String {
        json!({"port":self.port,"token":self.token}).to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn send(port: u16, v: &Value) -> Value {
        let mut s = TcpStream::connect((Ipv4Addr::LOCALHOST, port)).unwrap();
        s.set_read_timeout(Some(Duration::from_secs(9))).unwrap();
        writeln!(&mut s, "{v}").unwrap();
        serde_json::from_reader(s).unwrap()
    }
    #[test]
    fn authenticated_request_over_loopback_only() {
        let server = Transport::start(&egui::Context::default()).unwrap();
        let port = server.port();
        assert_eq!(
            send(port, &json!({"method":"selection","token":"no"}))["error"],
            "unauthorized"
        );
        let cfg: Value = serde_json::from_str(&server.config()).unwrap();
        let client = std::thread::spawn(move || {
            send(port, &json!({"method":"selection","token":cfg["token"]}))
        });
        let call = server
            .incoming
            .recv_timeout(Duration::from_secs(4))
            .unwrap();
        assert_eq!(call.request, json!({"method":"selection"}));
        call.reply.send(json!({"ok":true,"node":"first"})).unwrap();
        assert_eq!(client.join().unwrap()["node"], "first");
        // A blocking connect to a *closed* loopback port takes seconds on
        // Windows. Observe worker shutdown first, then probe the listener.
        drop(server._lifetime);
        assert!(matches!(
            server.incoming.recv_timeout(Duration::from_secs(3)),
            Err(mpsc::RecvTimeoutError::Disconnected)
        ));
        let addr = (Ipv4Addr::LOCALHOST, port).into();
        assert!(TcpStream::connect_timeout(&addr, Duration::from_millis(150)).is_err());
    }
}
