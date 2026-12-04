use api::KitViewDto;

use super::*;

/// A kit's state, `shown` where, with no view.
fn state(shown: KitShownDto) -> RecoveryKitStateDto {
    RecoveryKitStateDto {
        shown,
        confirms: true,
        last_view: None,
        views_damaged: false,
    }
}

/// The page asks for the password only where it may show the kit, and
/// says why only the command shows it otherwise.
#[test]
fn the_kits_page_asks_for_the_password_only_where_it_may_show_the_kit() {
    assert_eq!(kit_page(KitShownDto::Here), KitPage::Asks);
    assert_eq!(
        kit_page(KitShownDto::SignInOff),
        KitPage::CommandOnly(msg::UI_RECOVERY_KIT_SIGN_IN_OFF)
    );
    assert_eq!(
        kit_page(KitShownDto::Connection),
        KitPage::CommandOnly(msg::UI_RECOVERY_KIT_CONNECTION)
    );
    assert_eq!(
        kit_page(KitShownDto::Lapsed),
        KitPage::CommandOnly(msg::UI_RECOVERY_KIT_LAPSED)
    );
    assert_eq!(kit_page(KitShownDto::Confirmed), KitPage::Confirmed);
}

/// The seed is shown only as 13 groups of four Crockford characters.
#[test]
fn the_seed_is_shown_only_as_thirteen_groups_of_four_crockford_characters() {
    let seed: Vec<String> = (0..13).map(|_| "K7QM".to_owned()).collect();
    assert_eq!(seed_groups(&seed), Some(seed.as_slice()));
    assert_eq!(seed_groups(&seed[..12]), None);
    let mut longer = seed.clone();
    longer.push("K7QM".to_owned());
    assert_eq!(seed_groups(&longer), None);
    for wrong in ["K7Q", "K7QMM", "K7QU", "k7qm", "K7-M"] {
        let mut groups = seed.clone();
        groups[6] = wrong.to_owned();
        assert_eq!(seed_groups(&groups), None, "{wrong}");
    }
}

/// The kit's date is the day in the viewer's offset, and none for a time
/// that can't be read.
#[test]
fn the_kits_date_is_the_viewers_day() {
    let utc = jiff::tz::Offset::UTC;
    assert_eq!(
        made_on("2026-11-18T23:30:00Z", utc).as_deref(),
        Some("2026-11-18")
    );
    assert_eq!(
        made_on("2026-11-18T23:30:00Z", jiff::tz::Offset::constant(2)).as_deref(),
        Some("2026-11-19")
    );
    assert_eq!(
        made_on("2026-11-18T00:30:00Z", jiff::tz::Offset::constant(-5)).as_deref(),
        Some("2026-11-17")
    );
    assert_eq!(made_on("yesterday", utc), None);
}

/// A wrong password is the field's error, a kit the page may no longer
/// open reads the state again, and anything else is said on the page.
#[test]
fn a_refused_kit_is_the_password_fields_or_the_pages() {
    assert_eq!(
        open_refusal(ErrorCode::StepUpFailed),
        KitRefusal::Password(msg::UI_RECOVERY_KIT_STEP_UP_FAILED)
    );
    assert_eq!(open_refusal(ErrorCode::KitCommandOnly), KitRefusal::Reread);
    assert_eq!(
        open_refusal(ErrorCode::RecoveryKitConfirmed),
        KitRefusal::Confirmed
    );
    assert_eq!(
        open_refusal(ErrorCode::RecoveryKitViewsDamaged),
        KitRefusal::Said
    );
    assert_eq!(
        open_refusal(ErrorCode::RecoveryKitGroupWrong),
        KitRefusal::Said
    );
}

/// A Download refused as past its 10 minutes drops the kit and asks for the
/// password again; the page's other refusals stand as they do for the kit.
#[test]
fn a_refused_download_reopens_the_kit_or_is_said() {
    assert_eq!(
        download_refusal(ErrorCode::RecoveryKitNotOpen),
        KitRefusal::Reopen
    );
    assert_eq!(
        download_refusal(ErrorCode::KitCommandOnly),
        KitRefusal::Reread
    );
    assert_eq!(
        download_refusal(ErrorCode::RecoveryKitConfirmed),
        KitRefusal::Confirmed
    );
    assert_eq!(
        download_refusal(ErrorCode::RecoveryKitViewsDamaged),
        KitRefusal::Said
    );
    assert_eq!(download_refusal(ErrorCode::StepUpFailed), KitRefusal::Said);
}

/// A Download the hub recorded is saved only while the page holds the kit
/// and its session goes on; otherwise the sheet is gone and nothing is said.
#[test]
fn a_recorded_download_is_saved_only_from_a_kit_still_held() {
    assert_eq!(download_recorded(true, false), DownloadRecorded::Save);
    assert_eq!(download_recorded(false, false), DownloadRecorded::Gone);
    assert_eq!(download_recorded(true, true), DownloadRecorded::Gone);
    assert_eq!(download_recorded(false, true), DownloadRecorded::Gone);
}

/// A wrong group is the group's field's error and a wrong password the
/// password's; a lapsed group asks for a new one.
#[test]
fn a_refused_confirmation_is_the_fields_its_words_are_of() {
    assert_eq!(
        confirm_refusal(ErrorCode::StepUpFailed),
        KitRefusal::Password(msg::UI_RECOVERY_KIT_CONFIRM_STEP_UP_FAILED)
    );
    assert_eq!(
        confirm_refusal(ErrorCode::RecoveryKitGroupWrong),
        KitRefusal::Group(msg::ERROR_RECOVERY_KIT_GROUP_WRONG)
    );
    assert_eq!(
        confirm_refusal(ErrorCode::RecoveryKitGroupLapsed),
        KitRefusal::NewGroup
    );
    assert_eq!(
        confirm_refusal(ErrorCode::KitCommandOnly),
        KitRefusal::Reread
    );
    assert_eq!(
        confirm_refusal(ErrorCode::RecoveryKitConfirmed),
        KitRefusal::Confirmed
    );
    assert_eq!(
        confirm_refusal(ErrorCode::RecoveryKitViewsDamaged),
        KitRefusal::Said
    );
}

/// The banner shows on every page but the kit's own while the kit waits,
/// and nowhere once it is confirmed or before the hub said how it stands.
#[test]
fn the_banner_shows_off_the_kits_pages_while_the_kit_waits() {
    for shown in [
        KitShownDto::Here,
        KitShownDto::SignInOff,
        KitShownDto::Connection,
        KitShownDto::Lapsed,
    ] {
        let waiting = state(shown);
        assert!(waits(&waiting), "{shown:?}");
        assert!(banner_shown(Some(&waiting), "/settings"));
        assert!(banner_shown(Some(&waiting), "/"));
        assert!(!banner_shown(Some(&waiting), "/recovery-kit"));
        assert!(!banner_shown(Some(&waiting), "/recovery-kit/"));
        assert!(!banner_shown(Some(&waiting), "/recovery-kit/confirm"));
    }
    let confirmed = state(KitShownDto::Confirmed);
    assert!(!waits(&confirmed));
    assert!(!banner_shown(Some(&confirmed), "/settings"));
    assert!(!banner_shown(None, "/settings"));
}

/// Settings says whether the kit waits, and after the 7 days that only
/// the command shows it.
#[test]
fn settings_says_whether_the_kit_waits_and_where_it_is_shown() {
    assert_eq!(
        status_words(&state(KitShownDto::Here)),
        msg::UI_RECOVERY_KIT_STATUS_WAITING
    );
    assert_eq!(
        status_words(&state(KitShownDto::Connection)),
        msg::UI_RECOVERY_KIT_STATUS_WAITING
    );
    assert_eq!(
        status_words(&state(KitShownDto::Lapsed)),
        msg::UI_RECOVERY_KIT_STATUS_LAPSED
    );
    assert_eq!(
        status_words(&state(KitShownDto::Confirmed)),
        msg::UI_RECOVERY_KIT_STATUS_CONFIRMED
    );
}

/// The banner links to the kit's page in its 7 days, and after them says
/// only the command shows it and links to the confirmation.
#[test]
fn after_the_seven_days_the_banner_leads_to_the_confirmation() {
    for shown in [
        KitShownDto::Here,
        KitShownDto::SignInOff,
        KitShownDto::Connection,
    ] {
        assert_eq!(
            banner_words(&state(shown)),
            (
                msg::UI_RECOVERY_KIT_BANNER,
                msg::UI_RECOVERY_KIT_BANNER_LINK,
                KIT_PATH
            ),
            "{shown:?}"
        );
    }
    assert_eq!(
        banner_words(&state(KitShownDto::Lapsed)),
        (
            msg::UI_RECOVERY_KIT_BANNER_LAPSED,
            msg::UI_RECOVERY_KIT_CONFIRM,
            CONFIRM_PATH
        )
    );
}

/// Settings names the last view, how, by whom, from where and when, in one
/// sentence; none before the first, and a damaged file of views is to be
/// moved aside.
#[test]
fn settings_names_the_kits_last_view_in_one_sentence() {
    let when = |at: &str| format!("when {at}");
    let waiting = state(KitShownDto::Here);
    assert_eq!(
        last_view_words(&waiting, when),
        (msg::UI_RECOVERY_KIT_NEVER_VIEWED, Vec::new())
    );
    let page = KitViewDto {
        way: KitWayDto::Page,
        at: "2026-11-18T08:00:00Z".to_owned(),
        user: None,
        peer: Some("192.0.2.7".to_owned()),
    };
    let viewed = |view: &KitViewDto| RecoveryKitStateDto {
        last_view: Some(view.clone()),
        ..waiting.clone()
    };
    let peer = ("peer", MsgArg::Text("192.0.2.7".to_owned()));
    let at = ("when", MsgArg::Text("when 2026-11-18T08:00:00Z".to_owned()));
    assert_eq!(
        last_view_words(&viewed(&page), when),
        (
            msg::UI_RECOVERY_KIT_VIEWED_PAGE,
            vec![peer.clone(), at.clone()]
        )
    );
    let download = KitViewDto {
        way: KitWayDto::Download,
        ..page.clone()
    };
    assert_eq!(
        last_view_words(&viewed(&download), when),
        (msg::UI_RECOVERY_KIT_VIEWED_DOWNLOAD, vec![peer, at.clone()])
    );
    let command = KitViewDto {
        way: KitWayDto::Command,
        user: Some("nick".to_owned()),
        peer: None,
        ..page.clone()
    };
    assert_eq!(
        last_view_words(&viewed(&command), when),
        (
            msg::UI_RECOVERY_KIT_VIEWED_COMMAND,
            vec![("user", MsgArg::Text("nick".to_owned())), at]
        )
    );
    let damaged = RecoveryKitStateDto {
        views_damaged: true,
        ..waiting
    };
    assert_eq!(
        last_view_words(&damaged, when),
        (msg::UI_RECOVERY_KIT_VIEWS_DAMAGED, Vec::new())
    );
}

/// A read that failed leaves a state already read as it was, and is what
/// the page knows before any.
#[test]
fn a_failed_read_keeps_what_the_hub_said_before() {
    let failed = KitRead::Failed(Sentence::new("The hub didn't answer.", None));
    let waiting = KitRead::Read(state(KitShownDto::Here));
    assert_eq!(waiting.clone().answered(failed.clone()), waiting);
    assert_eq!(KitRead::Unread.answered(failed.clone()), failed);
    let confirmed = KitRead::Read(state(KitShownDto::Confirmed));
    assert_eq!(failed.clone().answered(waiting.clone()), waiting);
    assert_eq!(waiting.answered(confirmed.clone()), confirmed);
    assert_eq!(confirmed.state(), Some(&state(KitShownDto::Confirmed)));
    assert_eq!(failed.state(), None);
    assert_eq!(KitRead::Unread.state(), None);
}

/// A read sent before the page confirmed the kit doesn't stand, nor one
/// older than the answer that stands; one sent after does.
#[test]
fn a_read_sent_before_a_confirmation_never_stands() {
    let mut order = ReadOrder::default();
    let before = order.send();
    order.change();
    let after = order.send();
    assert!(!order.take(before), "the read before the confirmation");
    assert!(order.take(after));
    let older = order.send();
    let newer = order.send();
    assert!(order.take(newer));
    assert!(
        !order.take(older),
        "an answer older than the one that stands"
    );
    assert!(!order.take(newer), "the same answer again");
}

/// A confirmation leaves nothing waiting and nothing to confirm.
#[test]
fn a_confirmed_kit_waits_no_more() {
    let mut kit = RecoveryKitStateDto {
        last_view: Some(KitViewDto {
            way: KitWayDto::Page,
            at: "2026-11-18T08:00:00Z".to_owned(),
            user: None,
            peer: None,
        }),
        ..state(KitShownDto::Lapsed)
    };
    let last_view = kit.last_view.clone();
    confirmed(&mut kit);
    assert_eq!(
        kit,
        RecoveryKitStateDto {
            shown: KitShownDto::Confirmed,
            confirms: false,
            last_view,
            views_damaged: false,
        }
    );
    assert!(!waits(&kit));
}

/// The confirmation's page says the kit is confirmed, says only the
/// command confirms it where the page may not, and otherwise shows the
/// form, after the 7 days too; it asks for a group once, for the form.
#[test]
fn the_confirmations_page_shows_the_form_only_where_it_may_confirm() {
    let refused = |shown| RecoveryKitStateDto {
        confirms: false,
        ..state(shown)
    };
    assert_eq!(
        confirm_page(&state(KitShownDto::Confirmed)),
        ConfirmPage::Confirmed
    );
    assert_eq!(
        confirm_page(&refused(KitShownDto::Confirmed)),
        ConfirmPage::Confirmed
    );
    assert_eq!(
        confirm_page(&refused(KitShownDto::SignInOff)),
        ConfirmPage::CommandOnly
    );
    assert_eq!(
        confirm_page(&refused(KitShownDto::Lapsed)),
        ConfirmPage::CommandOnly
    );
    assert_eq!(confirm_page(&state(KitShownDto::Here)), ConfirmPage::Form);
    assert_eq!(confirm_page(&state(KitShownDto::Lapsed)), ConfirmPage::Form);
    assert!(asks_group(Some(&state(KitShownDto::Here)), false));
    assert!(!asks_group(Some(&state(KitShownDto::Here)), true));
    assert!(!asks_group(Some(&refused(KitShownDto::Here)), false));
    assert!(!asks_group(Some(&state(KitShownDto::Confirmed)), false));
    assert!(!asks_group(None, false));
}

/// A wrong group is the group field's error alone, a wrong password the
/// password field's alone, and any other refusal clears both.
#[test]
fn a_refused_confirmation_marks_one_field_at_most() {
    assert_eq!(
        field_errors(KitRefusal::Group(msg::ERROR_RECOVERY_KIT_GROUP_WRONG)),
        FieldErrors {
            group: Some(msg::ERROR_RECOVERY_KIT_GROUP_WRONG),
            password: None,
        }
    );
    assert_eq!(
        field_errors(KitRefusal::Password(
            msg::UI_RECOVERY_KIT_CONFIRM_STEP_UP_FAILED
        )),
        FieldErrors {
            group: None,
            password: Some(msg::UI_RECOVERY_KIT_CONFIRM_STEP_UP_FAILED),
        }
    );
    for other in [
        KitRefusal::NewGroup,
        KitRefusal::Reread,
        KitRefusal::Confirmed,
        KitRefusal::Said,
    ] {
        assert_eq!(field_errors(other), FieldErrors::default(), "{other:?}");
    }
}
