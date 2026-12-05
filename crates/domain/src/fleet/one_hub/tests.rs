use super::*;

#[test]
fn a_machine_that_serves_as_no_hub_may_be_paired_whatever_its_pin() {
    for pin in [
        PinPresence::Unpaired,
        PinPresence::Paired,
        PinPresence::Unreadable,
    ] {
        assert_eq!(decide_one_hub(false, pin), Ok(()), "{pin:?}");
    }
}

#[test]
fn a_hub_may_pin_no_hub() {
    assert_eq!(decide_one_hub(true, PinPresence::Unpaired), Ok(()));
}

#[test]
fn a_hub_is_refused_while_it_pins_a_hub_or_cant_tell() {
    assert_eq!(
        decide_one_hub(true, PinPresence::Paired),
        Err(OneHubRefused::Paired)
    );
    assert_eq!(
        decide_one_hub(true, PinPresence::Unreadable),
        Err(OneHubRefused::PinUnreadable)
    );
}
