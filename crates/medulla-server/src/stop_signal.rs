//! The stop signals of the server process (MEDULLA-DURABLE-KERNEL-R006.9).

use tracing::info;

/// Wait for a second stop signal while the stop runs. This task is no registered job: the stop
/// ends every registered job, and this one has to outlive them.
pub(crate) fn watch_for_second_signal() {
    tokio::spawn(exit_on_second_signal());
}

/// A second signal ends the process at once. Every answered write is on disk; a store that was
/// not closed yet is repaired and read by the next start.
async fn exit_on_second_signal() {
    if wait_for_shutdown_signal().await {
        tracing::error!(
            code = "SHUTDOWN_CUT_OFF",
            "a second signal ends the stop before every store is closed"
        );
        std::process::exit(crate::server_startup::EXIT_UNCLEAN_STOP);
    }
}

#[cfg(unix)]
pub(crate) async fn wait_for_shutdown_signal() -> bool {
    use tokio::signal::unix::{signal, SignalKind};
    // Installed one after the other: a failed SIGTERM handler must leave SIGINT
    // at its default disposition.
    let mut term = match signal(SignalKind::terminate()) {
        Ok(s) => s,
        Err(e) => {
            tracing::error!("failed to install SIGTERM handler: {e}");
            return false;
        }
    };
    let mut int = match signal(SignalKind::interrupt()) {
        Ok(s) => s,
        Err(e) => {
            tracing::error!("failed to install SIGINT handler: {e}");
            return false;
        }
    };
    tokio::select! {
        _ = term.recv() => info!("Received SIGTERM — graceful shutdown"),
        _ = int.recv()  => info!("Received SIGINT — graceful shutdown"),
    }
    true
}

/// Windows has no SIGTERM. A console process is asked to stop with Ctrl-C, Ctrl-Break (the
/// event a parent sends to a child it started in its own process group), a closing
/// console window, a logoff or a system shutdown; every one of them is a graceful stop, so
/// the replay window is sealed for the next start. TerminateProcess cannot be caught.
#[cfg(windows)]
pub(crate) async fn wait_for_shutdown_signal() -> bool {
    use tokio::signal::windows::{ctrl_break, ctrl_c, ctrl_close, ctrl_logoff, ctrl_shutdown};
    let installed = (|| {
        Ok::<_, std::io::Error>((
            ctrl_c()?,
            ctrl_break()?,
            ctrl_close()?,
            ctrl_logoff()?,
            ctrl_shutdown()?,
        ))
    })();
    let (mut c, mut b, mut close, mut logoff, mut down) = match installed {
        Ok(handlers) => handlers,
        Err(e) => {
            tracing::error!("failed to install the console shutdown handlers: {e}");
            return false;
        }
    };
    tokio::select! {
        _ = c.recv() => info!("Received Ctrl-C: graceful shutdown"),
        _ = b.recv() => info!("Received Ctrl-Break: graceful shutdown"),
        _ = close.recv() => info!("Received console close: graceful shutdown"),
        _ = logoff.recv() => info!("Received logoff: graceful shutdown"),
        _ = down.recv() => info!("Received system shutdown: graceful shutdown"),
    }
    true
}

#[cfg(not(any(unix, windows)))]
pub(crate) async fn wait_for_shutdown_signal() -> bool {
    if tokio::signal::ctrl_c().await.is_ok() {
        info!("Received Ctrl-C — graceful shutdown");
    }
    true
}
