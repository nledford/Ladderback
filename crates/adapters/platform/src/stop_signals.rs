//! The signals that end a local MCP session: what it does before they do
//! (§16, decision 206).

/// Has `before` run when Ctrl-C (`SIGINT`), Ctrl-\ (`SIGQUIT`) or `SIGTERM`
/// comes, and then ends the process as the signal's default action would.
/// A thread of its own takes them for the rest of the process.
#[cfg(unix)]
pub fn watch(before: fn()) -> std::io::Result<()> {
    todo!("watch the stop signals: {before:?}")
}
