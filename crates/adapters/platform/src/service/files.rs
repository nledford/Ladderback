//! The service files: a systemd unit and a launchd plist, each a fixed
//! template with the paths quoted by the file's own rules.

use domain::service::ServicePath;

use super::{KILL_AFTER, RESTART_STATUS, SERVICE_MANAGED, START_LIMIT, WATCHDOG};

/// The unit's first line. A file at the unit's place without it as a whole
/// line was not written by `install-service`, and is never touched.
pub const SYSTEMD_MARK: &str =
    "# Written by `ladderback install-service`; `ladderback remove-service` removes it.";

/// The plist's third line, after the XML declaration and the doctype; the
/// same rule as [`SYSTEMD_MARK`].
pub const LAUNCHD_MARK: &str =
    "<!-- Written by `ladderback install-service`; `ladderback remove-service` removes it. -->";

/// The systemd user unit that runs `program serve --service-managed`. Its
/// cache folder is the one systemd makes for it, private to the user, which
/// the agent is pointed at (decision 59). systemd waits [`KILL_AFTER`] for it
/// to stop, and starts it again 10 s after any exit systemd didn't ask for,
/// a SIGTERM another program sent among them (#1035); a restart's
/// [`RESTART_STATUS`] doesn't mark the unit failed (decision 94). Files the
/// agent and its children create are its user's alone (`UMask=0077`, #1139).
/// Its start lasts until the agent says it is ready, at its scheduler's
/// first pass, for up to [`START_LIMIT`]; after it, an agent that doesn't feed
/// the watchdog for [`WATCHDOG`] is stopped, in order, and started again
/// (decision 201).
pub fn systemd_unit(program: &ServicePath) -> String {
    format!(
        "{SYSTEMD_MARK}\n\
         [Unit]\n\
         Description=Ladderback, a backup manager for rustic\n\
         Documentation=https://github.com/nledford/Ladderback\n\
         \n\
         [Service]\n\
         Type=notify\n\
         NotifyAccess=main\n\
         ExecStart=:{} serve {SERVICE_MANAGED}\n\
         CacheDirectory=ladderback\n\
         CacheDirectoryMode=0700\n\
         Environment=LADDERBACK_CACHE_DIR=%C/ladderback\n\
         KillMode=mixed\n\
         UMask=0077\n\
         TimeoutStartSec={start_limit}min\n\
         TimeoutStopSec={kill_after}\n\
         TimeoutAbortSec={kill_after}\n\
         WatchdogSec={watchdog}\n\
         WatchdogSignal=SIGTERM\n\
         Restart=always\n\
         RestartSec=10\n\
         SuccessExitStatus={RESTART_STATUS}\n\
         \n\
         [Install]\n\
         WantedBy=default.target\n",
        systemd_word(program.as_str()),
        kill_after = KILL_AFTER.as_secs(),
        start_limit = START_LIMIT.as_secs() / 60,
        watchdog = WATCHDOG.as_secs(),
    )
}

/// `text` as one quoted word of a systemd command line, `%` (a specifier)
/// doubled so that it stays text. The `:` before it in `ExecStart=` keeps
/// systemd from expanding a variable in it (systemd 243 and later), and a
/// `ServicePath` holds no quote, backslash or control character, so nothing
/// else in it means anything to systemd.
fn systemd_word(text: &str) -> String {
    format!("\"{}\"", text.replace('%', "%%"))
}

/// The launchd agent labeled `label` that runs `program serve
/// --service-managed` from login on, and again after any exit launchd didn't
/// ask for (`KeepAlive` true, #1035): a `bootout` unloads the agent, so only
/// that stops it for good. It writes its log to `log`, and launchd waits
/// [`KILL_AFTER`] for it to stop.
pub fn launchd_plist(label: &str, program: &ServicePath, log: &ServicePath) -> String {
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
         <!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n\
         {LAUNCHD_MARK}\n\
         <plist version=\"1.0\">\n\
         <dict>\n\
         \t<key>Label</key>\n\
         \t<string>{}</string>\n\
         \t<key>ProgramArguments</key>\n\
         \t<array>\n\
         \t\t<string>{}</string>\n\
         \t\t<string>serve</string>\n\
         \t\t<string>{SERVICE_MANAGED}</string>\n\
         \t</array>\n\
         \t<key>RunAtLoad</key>\n\
         \t<true/>\n\
         \t<key>KeepAlive</key>\n\
         \t<true/>\n\
         \t<key>ExitTimeOut</key>\n\
         \t<integer>{kill_after}</integer>\n\
         \t<key>StandardErrorPath</key>\n\
         \t<string>{}</string>\n\
         </dict>\n\
         </plist>\n",
        xml_text(label),
        xml_text(program.as_str()),
        xml_text(log.as_str()),
        kill_after = KILL_AFTER.as_secs(),
    )
}

/// `text` as XML character data.
fn xml_text(text: &str) -> String {
    let mut escaped = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => escaped.push_str("&amp;"),
            '<' => escaped.push_str("&lt;"),
            '>' => escaped.push_str("&gt;"),
            _ => escaped.push(c),
        }
    }
    escaped
}
