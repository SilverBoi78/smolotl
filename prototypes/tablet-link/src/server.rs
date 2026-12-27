//! Serves the drawing page to one tablet on the local network.
//!
//! Off until the user asks for it. The pairing token travels in the URL
//! fragment, which browsers do not send in the HTTP request, and must be the
//! first WebSocket message. Traffic is plain HTTP, so others on the same
//! network could read it.

use crate::doc::{Doc, H, MAX_BRUSH, PALETTE, Point, W};
use axum::{
    Router,
    extract::{State, ws::{CloseFrame, Message, WebSocket, WebSocketUpgrade}},
    http::header,
    response::{Html, IntoResponse},
    routing::get,
    serve::ListenerExt,
};
use serde::Deserialize;
use std::{
    net::{IpAddr, SocketAddr},
    sync::{Arc, Mutex, OnceLock},
    time::Duration,
};
use tokio::sync::{broadcast::error::RecvError, watch};

pub const PORT: u16 = 7878;
const MAX_POINTS: usize = 1024;

#[derive(Deserialize)]
#[serde(tag = "t", rename_all = "lowercase")]
enum Command {
    Hello { token: String },
    Stroke { seq: u32, begin: bool, color: Option<[u8; 3]>, pts: Vec<Point> },
    Undo { seq: u32 },
    Redo { seq: u32 },
    Ping { ts: f64 },
    Stats(Stats),
}

/// What the tablet measured. This is what the prototype is for.
#[derive(Deserialize, Clone, Debug, Default)]
pub struct Stats {
    pub pen: bool,
    pub pressure_min: f32,
    pub pressure_max: f32,
    pub samples_per_sec: f32,
    pub rtt_median_ms: f32,
    pub rtt_worst_ms: f32,
    /// Whether the browser gave us every pen sample or only one per frame.
    #[allow(dead_code)] // printed, not shown
    pub coalesced: bool,
}

pub struct Shared {
    pub doc: Mutex<Doc>,
    pub connected: Mutex<Option<Stats>>,
    token: Mutex<Option<String>>,
    /// Bumped when a session must end: a newer tablet joined or pairing stopped.
    session: watch::Sender<u64>,
    pub ui: OnceLock<eframe::egui::Context>,
}

impl Shared {
    pub fn new() -> Arc<Self> {
        Arc::new(Shared {
            doc: Mutex::new(Doc::new()),
            connected: Mutex::new(None),
            token: Mutex::new(None),
            session: watch::channel(0).0,
            ui: OnceLock::new(),
        })
    }
    fn repaint(&self) { if let Some(ui) = self.ui.get() { ui.request_repaint(); } }
}

pub struct Pairing {
    pub url: String,
    shared: Arc<Shared>,
    task: tokio::task::JoinHandle<()>,
}

impl Drop for Pairing {
    fn drop(&mut self) {
        *self.shared.token.lock().unwrap() = None;
        self.shared.session.send_modify(|n| *n += 1);
        self.task.abort();
    }
}

/// Private IPv4 addresses, the likeliest one first.
pub fn lan_addresses() -> Vec<IpAddr> {
    let mut found: Vec<_> = if_addrs::get_if_addrs().unwrap_or_default().into_iter()
        .filter(|i| matches!(i.ip(), IpAddr::V4(a) if a.is_private()))
        .collect();
    // Containers and VPNs also have private addresses; list real adapters first.
    found.sort_by_key(|i| !(i.name.starts_with('e') || i.name.starts_with('w') || i.name.starts_with('W')));
    found.into_iter().map(|i| i.ip()).collect()
}

pub fn start(rt: &tokio::runtime::Handle, shared: Arc<Shared>, ip: IpAddr) -> Result<Pairing, String> {
    let mut raw = [0u8; 16];
    getrandom::fill(&mut raw).map_err(|e| e.to_string())?;
    let token: String = raw.iter().map(|b| format!("{b:02x}")).collect();
    let addr = SocketAddr::new(ip, PORT);
    let listener = rt.block_on(tokio::net::TcpListener::bind(addr))
        .map_err(|e| format!("Could not open {addr}: {e}"))?;
    *shared.token.lock().unwrap() = Some(token.clone());

    let app = Router::new()
        .route("/", get(page))
        .route("/ws", get(upgrade))
        .with_state(shared.clone());
    // Without this, small packets wait for each other and strokes stutter.
    let listener = listener.tap_io(|s| { let _ = s.set_nodelay(true); });
    let task = rt.spawn(async move { let _ = axum::serve(listener, app).await; });
    Ok(Pairing { url: format!("http://{addr}/#{token}"), shared, task })
}

async fn page() -> impl IntoResponse {
    ([(header::CACHE_CONTROL, "no-store"), (header::REFERRER_POLICY, "no-referrer")],
     Html(include_str!("page.html")))
}

async fn upgrade(ws: WebSocketUpgrade, State(shared): State<Arc<Shared>>) -> impl IntoResponse {
    ws.max_message_size(64 * 1024).max_frame_size(64 * 1024)
        .on_upgrade(move |socket| session(socket, shared))
}

async fn close(mut socket: WebSocket, reason: &'static str) {
    let frame = CloseFrame { code: 4000, reason: reason.into() };
    let _ = socket.send(Message::Close(Some(frame))).await;
}

fn parse(msg: &Message) -> Option<Command> {
    match msg { Message::Text(t) => serde_json::from_str(t).ok(), _ => None }
}

async fn session(mut socket: WebSocket, shared: Arc<Shared>) {
    let hello = tokio::time::timeout(Duration::from_secs(5), socket.recv()).await;
    let ok = match hello {
        Ok(Some(Ok(m))) => matches!(parse(&m), Some(Command::Hello { token })
            if shared.token.lock().unwrap().as_ref() == Some(&token)),
        _ => false,
    };
    if !ok { return close(socket, "refused").await; }

    // Newest tablet wins, so a dropped connection never blocks reconnecting.
    let mut ended = shared.session.subscribe();
    let mut mine = 0;
    shared.session.send_modify(|n| { *n += 1; mine = *n; });
    ended.mark_unchanged();
    // Pairing may also have been switched off while we were joining.
    let stale = *ended.borrow() != mine || shared.token.lock().unwrap().is_none();
    if stale { return close(socket, "replaced").await; }

    let (snapshot, mut patches) = {
        let mut doc = shared.doc.lock().unwrap();
        doc.tablet_seq = 0;
        doc.subscribe()
    };
    *shared.connected.lock().unwrap() = Some(Stats::default());
    shared.repaint();
    println!("tablet connected");

    let welcome = serde_json::json!({ "t": "welcome", "w": W, "h": H, "palette": PALETTE }).to_string();
    let mut alive = socket.send(Message::Text(welcome.into())).await.is_ok()
        && socket.send(Message::Binary(snapshot.into())).await.is_ok();
    let mut replaced = false;

    while alive {
        tokio::select! {
            _ = ended.changed() => { replaced = true; break; }
            patch = patches.recv() => {
                let bytes = match patch {
                    Ok(p) => p.as_ref().clone(),
                    // Too slow to keep up: skip ahead with a full picture.
                    Err(RecvError::Lagged(_)) => {
                        let (full, rx) = shared.doc.lock().unwrap().subscribe();
                        patches = rx;
                        full
                    }
                    Err(RecvError::Closed) => break,
                };
                alive = socket.send(Message::Binary(bytes.into())).await.is_ok();
            }
            msg = socket.recv() => {
                let Some(Ok(msg)) = msg else { break };
                if matches!(msg, Message::Ping(_) | Message::Pong(_)) { continue; }
                match parse(&msg) {
                    Some(Command::Ping { ts }) => {
                        let pong = serde_json::json!({ "t": "pong", "ts": ts }).to_string();
                        alive = socket.send(Message::Text(pong.into())).await.is_ok();
                    }
                    Some(Command::Stats(s)) => {
                        println!("{s:?}");
                        *shared.connected.lock().unwrap() = Some(s);
                        shared.repaint();
                    }
                    Some(cmd) => {
                        if !edit(&shared, cmd) { break; }
                        shared.repaint();
                    }
                    None => break,
                }
            }
        }
    }

    if replaced {
        close(socket, "replaced").await;
    }
    // Only clear the status if no newer tablet has taken over.
    if *shared.session.borrow() == mine || shared.token.lock().unwrap().is_none() {
        *shared.connected.lock().unwrap() = None;
    }
    shared.repaint();
    println!("tablet disconnected");
}

/// Applies one tablet edit. Returns false if the message is not acceptable.
fn edit(shared: &Shared, cmd: Command) -> bool {
    let mut doc = shared.doc.lock().unwrap();
    match cmd {
        Command::Stroke { seq, begin, color, mut pts } => {
            if pts.is_empty() || pts.len() > MAX_POINTS { return false; }
            for p in &mut pts {
                p[0] = p[0].clamp(-W, 2 * W);
                p[1] = p[1].clamp(-H, 2 * H);
                p[2] = p[2].clamp(1, MAX_BRUSH);
            }
            doc.tablet_seq = seq;
            if begin { doc.begin_stroke(); }
            doc.apply_stroke(&pts, color);
        }
        Command::Undo { seq } => { doc.tablet_seq = seq; doc.undo(); }
        Command::Redo { seq } => { doc.tablet_seq = seq; doc.redo(); }
        _ => return false,
    }
    true
}
