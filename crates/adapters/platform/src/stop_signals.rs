//! The signals that end a local MCP session: what it does before they do
//! (§16, decision 206).

/// Has `before` run when Ctrl-C (`SIGINT`), Ctrl-\ (`SIGQUIT`) or `SIGTERM`
/// comes, and then ends the process as the signal's default action would.
/// A thread of its own takes them for the rest of the process.
#[cfg(unix)]
pub fn watch(before: fn()) -> std::io::Result<()> {
    use signal_hook::consts::{SIGINT, SIGQUIT, SIGTERM};

    let mut signals = signal_hook::iterator::Signals::new([SIGINT, SIGQUIT, SIGTERM])?;
    std::thread::Builder::new()
        .name("stop-signals".to_owned())
        .spawn(move || {
            for signal in signals.forever() {
                before();
                // Returns only for a signal whose default is to go on.
                let _ = signal_hook::low_level::emulate_default_handler(signal);
            }
        })?;
    Ok(())
}
