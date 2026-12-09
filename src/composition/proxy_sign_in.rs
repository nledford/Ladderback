//! Reverse-proxy sign-in at start (§10.1, decision 214): the account and
//! the group `[serve.proxy-auth]` names, looked up in the system's
//! databases, and where the proxy socket goes.

use std::path::{Path, PathBuf};

use domain::planning::{ProxyAccount, ProxyAuthSettings};
use l10n::msg;

use super::{Refused, plain, text};

/// What the daemon serves proxy sign-in with.
pub(crate) struct ProxySignIn {
    pub(crate) auth: http_adapter::ProxyAuth,
    pub(crate) socket: http_adapter::ProxySocket,
    /// The socket's group by the name `socket-group` gives it.
    pub(crate) group: Option<String>,
}

/// The proxy sign-in `settings` ask for, on a daemon whose sign-in is on
/// as `sign_in_on` says, with its data folder at `data_dir`.
///
/// # Errors
///
/// Sign-in is off, or an account, a name or a group can't be used.
pub(crate) fn proxy_sign_in(
    settings: ProxyAuthSettings,
    sign_in_on: bool,
    data_dir: Option<&Path>,
) -> Result<ProxySignIn, Refused> {
    if !sign_in_on {
        return Err(plain(msg::CLI_PROXY_AUTH_NEEDS_PASSWORD));
    }
    let account = match settings.account {
        ProxyAccount::Uid(uid) => uid,
        ProxyAccount::Name(name) => match platform::os_user::user_id(&name) {
            Ok(Some(uid)) => uid,
            Ok(None) | Err(_) => {
                return Err(Refused {
                    message: msg::CLI_PROXY_ACCOUNT_UNKNOWN,
                    args: vec![("account", text(name))],
                });
            }
        },
    };
    let auth = http_adapter::ProxyAuth::new(settings.admin_user, account)
        .map_err(|http_adapter::InvalidProxyAdminUser| plain(msg::CLI_INVALID_PROXY_ADMIN_USER))?;
    let gid = match &settings.socket_group {
        None => None,
        Some(name) => match platform::os_user::group_id(name) {
            Ok(Some(gid)) => Some(gid),
            Ok(None) | Err(_) => return Err(group_refused(name)),
        },
    };
    let (path, own_folder) = match (settings.socket, data_dir) {
        (Some(path), _) => (PathBuf::from(path.as_str()), false),
        (None, Some(data_dir)) => (data_dir.join("proxy").join("ladderback.sock"), true),
        (None, None) => return Err(plain(msg::CLI_NO_DATA_DIR)),
    };
    Ok(ProxySignIn {
        auth,
        socket: http_adapter::ProxySocket {
            path,
            group: gid,
            own_folder,
        },
        group: settings.socket_group,
    })
}

fn group_refused(name: &str) -> Refused {
    Refused {
        message: msg::CLI_PROXY_SOCKET_GROUP_REFUSED,
        args: vec![("group", text(name))],
    }
}

/// Why `proxy`'s socket can't be listened on, as a message.
pub(crate) fn socket_refused(
    proxy: &ProxySignIn,
    refusal: http_adapter::ProxySocketRefusal,
) -> Refused {
    let path = ("path", text(proxy.socket.path.display()));
    match refusal {
        http_adapter::ProxySocketRefusal::InUse => Refused {
            message: msg::CLI_PROXY_SOCKET_IN_USE,
            args: vec![path],
        },
        http_adapter::ProxySocketRefusal::NotASocket => Refused {
            message: msg::CLI_PROXY_SOCKET_NOT_SOCKET,
            args: vec![path],
        },
        // The group was found at start: the daemon's user isn't in it.
        http_adapter::ProxySocketRefusal::Group(_) => {
            group_refused(proxy.group.as_deref().unwrap_or_default())
        }
        http_adapter::ProxySocketRefusal::Unusable(error) => Refused {
            message: msg::CLI_PROXY_SOCKET_UNUSABLE,
            args: vec![path, ("detail", text(error))],
        },
        http_adapter::ProxySocketRefusal::SharedFolder => Refused {
            message: msg::CLI_PROXY_SOCKET_FOLDER_SHARED,
            args: vec![path],
        },
        http_adapter::ProxySocketRefusal::Replaced => Refused {
            message: msg::CLI_PROXY_SOCKET_REPLACED,
            args: vec![path],
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn settings(socket: Option<&str>, socket_group: Option<&str>) -> ProxyAuthSettings {
        ProxyAuthSettings {
            account: ProxyAccount::Uid(1000),
            admin_user: "demo-admin".to_owned(),
            socket: socket.map(|path| domain::planning::ProxySocketPath::parse(path).unwrap()),
            socket_group: socket_group.map(str::to_owned),
        }
    }

    #[test]
    fn without_a_socket_path_the_socket_is_in_a_folder_of_its_own_in_the_data_folder() {
        let Ok(proxy) = proxy_sign_in(settings(None, None), true, Some(Path::new("/srv/demo")))
        else {
            panic!("refused");
        };
        assert_eq!(
            proxy.socket.path,
            Path::new("/srv/demo/proxy/ladderback.sock")
        );
        assert!(proxy.socket.own_folder, "the daemon makes and closes it");
    }

    #[test]
    fn a_configured_socket_path_leaves_its_folder_to_the_person() {
        let Ok(proxy) = proxy_sign_in(
            settings(Some("/run/ladderback/ladderback.sock"), None),
            true,
            Some(Path::new("/srv/demo")),
        ) else {
            panic!("refused");
        };
        assert_eq!(
            proxy.socket.path,
            Path::new("/run/ladderback/ladderback.sock")
        );
        assert!(
            !proxy.socket.own_folder,
            "the daemon would chmod a shared folder"
        );
    }

    #[test]
    fn a_socket_group_the_system_doesnt_know_refuses_startup() {
        let Err(refused) = proxy_sign_in(
            settings(None, Some("ladderback-demo-no-such-group")),
            true,
            Some(Path::new("/srv/demo")),
        ) else {
            panic!("an unknown group was accepted");
        };
        assert_eq!(refused.message, msg::CLI_PROXY_SOCKET_GROUP_REFUSED);
    }
}
