use std::assert_matches;
use std::net::{IpAddr, Ipv4Addr};

use async_trait::async_trait;
use domain::Timestamp;
use domain::access::permissions::{Level, Permission};
use domain::planning::{AgentConfig, DryRunAllowlist, DryRunFolder, RepositoryConfig};
use domain::{RepositoryAlias, RepositoryId};
use futures::FutureExt;

use super::*;
use crate::fakes::{
    FakeClock, InMemoryAdminPassword, InMemoryApiTokenStore, InMemoryConfigStore,
    InMemorySessionStore, SeededRandom,
};
use crate::ports::RecordError;

const HOME: IpAddr = IpAddr::V4(Ipv4Addr::new(192, 0, 2, 10));

fn password(text: &str) -> Password {
    Password::parse(text.to_owned()).unwrap()
}

fn access() -> Access {
    Access::new(
        Arc::new(InMemoryAdminPassword::with("demo-admin-pass")),
        Arc::new(SeededRandom::new(7)),
        Arc::new(FakeClock::new(
            Timestamp::from_second(1_800_000_000).unwrap(),
        )),
        Arc::new(InMemoryApiTokenStore::new()),
        Arc::new(InMemorySessionStore::new()),
    )
}

/// A configuration with something else in it, so a change is seen to keep
/// the rest.
fn allowlisted() -> AgentConfig {
    AgentConfig::default().with_dry_run_allowlist(
        DryRunAllowlist::new(vec![DryRunFolder::parse("/srv/demo").unwrap()]).unwrap(),
    )
}

fn over(config: AgentConfig) -> (WithoutToken, Arc<InMemoryConfigStore>) {
    let store = Arc::new(InMemoryConfigStore::new());
    store.save(&config).now_or_never().unwrap().unwrap();
    let without_token = WithoutToken::new(store.clone(), Arc::default());
    (without_token, store)
}

fn widened() -> Permissions {
    Permissions::default()
        .with(Permission::DaemonLog, Some(Level::Read))
        .unwrap()
}

#[test]
fn a_permission_not_granted_is_refused_naming_itself_and_one_granted_lets_through() {
    let read_only = Permissions::default()
        .with(Permission::BackupRuns, None)
        .unwrap();
    let (without_token, _) = over(AgentConfig::default().with_without_token(read_only));
    assert_matches!(
        without_token
            .allow(Permission::BackupRuns)
            .now_or_never()
            .unwrap(),
        Err(WithoutTokenRefused::Lacks(Permission::BackupRuns))
    );
    assert_matches!(
        without_token
            .allow(Permission::Backups)
            .now_or_never()
            .unwrap(),
        Ok(permissions) if permissions == read_only
    );
    assert_matches!(
        without_token
            .allow(Permission::DaemonLog)
            .now_or_never()
            .unwrap(),
        Err(WithoutTokenRefused::Lacks(Permission::DaemonLog))
    );
}

#[test]
fn with_sign_in_on_a_change_without_the_current_admin_password_changes_nothing() {
    let access = access();
    let (without_token, store) = over(allowlisted());
    for current in [None, Some(password("not-the-password"))] {
        let refused = without_token
            .change(Some(&access), HOME, current.as_ref(), widened())
            .now_or_never()
            .unwrap();
        assert_matches!(
            refused,
            Err(WithoutTokenChangeRefused::Password(
                PasswordRefused::WrongPassword
            ))
        );
    }
    assert_eq!(store.load().now_or_never().unwrap().unwrap(), allowlisted());
}

#[test]
fn with_sign_in_on_a_change_with_the_current_admin_password_is_kept_with_the_rest() {
    let access = access();
    let (without_token, store) = over(allowlisted());
    let changed = without_token
        .change(
            Some(&access),
            HOME,
            Some(&password("demo-admin-pass")),
            widened(),
        )
        .now_or_never()
        .unwrap();
    assert_matches!(changed, Ok(kept) if kept == widened());
    assert_eq!(
        store.load().now_or_never().unwrap().unwrap(),
        allowlisted().with_without_token(widened())
    );
}

/// With sign-in on, a body that asks for what is already held changes
/// nothing, so it is accepted without the admin password: a PUT takes its
/// GET's answer unchanged (§4.2, #1868).
#[test]
fn with_sign_in_on_a_change_to_what_is_held_needs_no_password() {
    let access = access();
    let held = widened();
    let (without_token, store) = over(AgentConfig::default().with_without_token(held));
    let accepted = without_token
        .change(Some(&access), HOME, None, held)
        .now_or_never()
        .unwrap();
    assert_matches!(accepted, Ok(kept) if kept == held);
    assert_eq!(
        store.load().now_or_never().unwrap().unwrap(),
        AgentConfig::default().with_without_token(held)
    );
}

/// A store whose file can't be read.
struct Unreadable;

fn unavailable() -> ConfigError {
    ConfigError::Unavailable {
        file: "config.toml".to_owned(),
        detail: "permission denied".to_owned(),
    }
}

#[async_trait]
impl ConfigStore for Unreadable {
    async fn load(&self) -> Result<AgentConfig, ConfigError> {
        Err(unavailable())
    }

    async fn save(&self, _: &AgentConfig) -> Result<(), ConfigError> {
        Err(unavailable())
    }

    async fn record_id(
        &self,
        _: &RepositoryAlias,
        _: &RepositoryConfig,
        _: &RepositoryId,
    ) -> Result<(), RecordError> {
        Err(RecordError::Store(unavailable()))
    }
}

#[test]
fn with_sign_in_on_a_change_without_a_password_needs_the_configuration() {
    let access = access();
    let without_token = WithoutToken::new(Arc::new(Unreadable), Arc::default());
    let refused = without_token
        .change(Some(&access), HOME, None, widened())
        .now_or_never()
        .unwrap();
    assert_matches!(refused, Err(WithoutTokenChangeRefused::Unavailable(_)));
}

#[test]
fn with_sign_in_off_a_change_needs_no_password() {
    let (without_token, store) = over(AgentConfig::default());
    let changed = without_token
        .change(None, HOME, None, widened())
        .now_or_never()
        .unwrap();
    assert_matches!(changed, Ok(kept) if kept == widened());
    assert_eq!(
        store
            .load()
            .now_or_never()
            .unwrap()
            .unwrap()
            .without_token(),
        widened()
    );
}

#[test]
fn with_sign_in_on_a_wrong_password_is_refused_even_when_the_rows_are_held() {
    let access = access();
    let held = widened();
    let (without_token, store) = over(AgentConfig::default().with_without_token(held));
    let refused = without_token
        .change(
            Some(&access),
            HOME,
            Some(&password("not-the-password")),
            held,
        )
        .now_or_never()
        .unwrap();
    assert_matches!(
        refused,
        Err(WithoutTokenChangeRefused::Password(
            PasswordRefused::WrongPassword
        ))
    );
    assert_eq!(
        store.load().now_or_never().unwrap().unwrap(),
        AgentConfig::default().with_without_token(held)
    );
}
