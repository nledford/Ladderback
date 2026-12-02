//! Steps of `features/execution/service_watchdog.feature` that run the real
//! daemon: a socket in a scratch folder stands in for systemd's
//! notification socket, named to the daemon by `NOTIFY_SOCKET`, with its
//! watchdog in `WATCHDOG_USEC` (§16, decision 201). The daemon is started by
//! the steps of `restart_from_settings.rs`, with `--service-managed` or
//! without.

use std::os::unix::net::UnixDatagram;
use std::sync::Arc;
use std::time::{Duration, Instant};

use cucumber::{given, then, when};

use super::{Agent, blocking, events_steps};

/// The stand-in manager's socket, and the folder that holds it.
#[derive(Default)]
pub struct ServiceWatchdogE2e {
    listening: Option<Listening>,
}

struct Listening {
    /// Short, under `/tmp`: a socket's path must fit in about 100 bytes.
    _folder: tempfile::TempDir,
    socket: Arc<UnixDatagram>,
}

/// How long the daemon may take from listening to its scheduler's first
/// pass: it has nothing queued and nothing scheduled.
const READY_WITHIN: Duration = Duration::from_secs(10);

fn listen(agent: &mut Agent, watchdog_pid: Option<&str>) {
    let folder = tempfile::Builder::new()
        .prefix("lb-notify")
        .tempdir_in("/tmp")
        .expect("a scratch folder for the socket");
    let path = folder.path().join("notify");
    let socket = UnixDatagram::bind(&path).expect("the manager's socket");
    let env = &mut agent.events.env;
    env.push(("NOTIFY_SOCKET".to_owned(), path.display().to_string()));
    env.push(("WATCHDOG_USEC".to_owned(), "2000000".to_owned()));
    if let Some(pid) = watchdog_pid {
        env.push(("WATCHDOG_PID".to_owned(), pid.to_owned()));
    }
    agent.service_watchdog.listening = Some(Listening {
        _folder: folder,
        socket: Arc::new(socket),
    });
}

#[given("a service manager listens for the agent's notices, with a 2-second watchdog")]
fn manager_listens(agent: &mut Agent) {
    listen(agent, None);
}

#[given(
    "a service manager listens for the agent's notices, with a 2-second watchdog for another process"
)]
fn manager_listens_for_another(agent: &mut Agent) {
    // Process 1 is never the daemon.
    listen(agent, Some("1"));
}

fn socket(agent: &Agent) -> Arc<UnixDatagram> {
    Arc::clone(
        &agent
            .service_watchdog
            .listening
            .as_ref()
            .expect("a service manager listens")
            .socket,
    )
}

/// The notices the manager hears within `within`, each as the daemon sent
/// it, until `enough` of them came.
async fn hear(agent: &Agent, within: Duration, enough: usize) -> Vec<String> {
    let socket = socket(agent);
    blocking(move || {
        let deadline = Instant::now() + within;
        let mut heard = Vec::new();
        let mut buffer = [0_u8; 512];
        while heard.len() < enough {
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                break;
            }
            socket.set_read_timeout(Some(left)).expect("a read timeout");
            match socket.recv(&mut buffer) {
                Ok(length) => heard.push(String::from_utf8_lossy(&buffer[..length]).into_owned()),
                Err(_) => break,
            }
        }
        heard
    })
    .await
}

#[then("the service manager hears that the agent is ready, then that it is alive")]
async fn hears_ready_then_alive(agent: &mut Agent) {
    let heard = hear(agent, READY_WITHIN, 2).await;
    assert_eq!(
        heard,
        ["READY=1", "WATCHDOG=1"],
        "{}",
        agent.events.whole_log()
    );
}

#[then("the service manager hears that the agent is ready")]
async fn hears_ready(agent: &mut Agent) {
    let heard = hear(agent, READY_WITHIN, 1).await;
    assert_eq!(heard, ["READY=1"], "{}", agent.events.whole_log());
}

#[then(expr = "the service manager hears that the agent is alive again within {int} seconds")]
async fn hears_alive_again(agent: &mut Agent, seconds: u64) {
    let heard = hear(agent, Duration::from_secs(seconds), 1).await;
    assert_eq!(heard, ["WATCHDOG=1"]);
}

#[then(expr = "the service manager hears nothing from the agent for {int} seconds")]
async fn hears_nothing(agent: &mut Agent, seconds: u64) {
    let heard = hear(agent, Duration::from_secs(seconds), 1).await;
    assert_eq!(heard, Vec::<String>::new(), "{}", agent.events.whole_log());
}

/// Sends the daemon SIGTERM right after a feed, so that the next one, a
/// second later, would come during its stop, and waits for it to exit.
#[when("the service manager stops the agent just after it is fed")]
async fn stops_after_a_feed(agent: &mut Agent) {
    let heard = hear(agent, Duration::from_secs(2), 1).await;
    assert_eq!(heard, ["WATCHDOG=1"], "{}", agent.events.whole_log());
    events_steps::Events::stop(agent).await;
}

#[then("the service manager heard nothing from the agent once it began to stop")]
async fn heard_nothing_once_stopping(agent: &mut Agent) {
    let heard = hear(agent, Duration::from_millis(100), 1).await;
    assert_eq!(heard, Vec::<String>::new(), "{}", agent.events.whole_log());
}
