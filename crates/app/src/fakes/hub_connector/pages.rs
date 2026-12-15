//! The loopback connector's faults around a report in pages (#2213): a hub
//! of a build before pages, a link that drops between a report's pages,
//! and the hub's grant pages lost with their link.

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use api::sync::{AgentFrame, HubFrame};
use domain::AgentId;
use domain::fleet::{
    Binding, KEY_BYTES, Nonce, PayloadDigest, ShapesRead, SignedMessage, grants_kind, repos_kind,
    welcome_kind,
};

use crate::fakes::FakeSigning;
use crate::pairing::HubPairing;
use crate::pairing::wire::{
    AgentMessage, HubMessage, agent_message, hub_envelope_frame, hub_message, read_welcome,
    welcome_payload,
};
use crate::ports::Signing as _;

/// What the test set of the pages' faults, for every link.
#[derive(Default)]
pub(super) struct PagesTap {
    /// Whether the hub's `Welcome` lists no shapes, as from a hub before
    /// pages.
    before_pages: AtomicBool,
    /// The report page on each link once the hub took which the link
    /// drops; 0 while none drops.
    ending_after: AtomicUsize,
    /// The hub's grant page on each link from which on it is lost with the
    /// link; 0 while none is.
    losing_from: AtomicUsize,
    /// The hub's grant pages that reached the agent, on every link, since
    /// the test last set the page from which they are lost.
    delivered: AtomicUsize,
}

impl PagesTap {
    pub(super) fn before_pages(&self) {
        self.before_pages.store(true, Ordering::SeqCst);
    }

    pub(super) fn end_after_report_page(&self, page: usize) {
        self.ending_after.store(page, Ordering::SeqCst);
    }

    pub(super) fn lose_grant_pages_from(&self, page: usize) {
        self.losing_from.store(page, Ordering::SeqCst);
        self.delivered.store(0, Ordering::SeqCst);
    }

    pub(super) fn grant_pages_delivered(&self) -> usize {
        self.delivered.load(Ordering::SeqCst)
    }
}

/// One link's side of the faults: its handshake, which a `Welcome` signed
/// again is bound to, and the report and grant pages it carried.
#[derive(Default)]
pub(super) struct LinkPages {
    connect: Option<(AgentId, Nonce)>,
    hub_nonce: Option<Nonce>,
    report_pages: usize,
    grant_pages: usize,
}

impl LinkPages {
    /// Notes the agent's `frame`: true when the link drops once the hub
    /// takes it.
    pub(super) fn sent(&mut self, tap: &PagesTap, frame: &AgentFrame) -> bool {
        match agent_message(frame) {
            Ok(AgentMessage::Connect(connect)) => {
                self.connect = Some((connect.agent_id, connect.agent_nonce));
                false
            }
            Ok(AgentMessage::Signed(envelope)) if envelope.kind == repos_kind() => {
                self.report_pages = self.report_pages.saturating_add(1);
                self.report_pages == tap.ending_after.load(Ordering::SeqCst)
            }
            _ => false,
        }
    }

    /// `answers` as they reach the agent, in order: those before the first
    /// lost as the error when one is, as the link drops with it.
    pub(super) async fn answered_all(
        &mut self,
        tap: &PagesTap,
        hub: &HubPairing,
        exporter: Option<[u8; KEY_BYTES]>,
        answers: Vec<HubFrame>,
    ) -> Result<Vec<HubFrame>, Vec<HubFrame>> {
        let mut kept = Vec::with_capacity(answers.len());
        for answer in answers {
            match self.answered(tap, hub, exporter, answer).await {
                Some(answer) => kept.push(answer),
                None => return Err(kept),
            }
        }
        Ok(kept)
    }

    /// `answer` as it reaches the agent over a link bound to `exporter`:
    /// none when it is lost, with the link. A `Welcome` from `hub`, whose
    /// signing is [`FakeSigning`], lists no shapes while the hub is before
    /// pages, signed again with the hub's key.
    async fn answered(
        &mut self,
        tap: &PagesTap,
        hub: &HubPairing,
        exporter: Option<[u8; KEY_BYTES]>,
        answer: HubFrame,
    ) -> Option<HubFrame> {
        let mut envelope = match hub_message(&answer) {
            Ok(HubMessage::Challenge(challenge)) => {
                self.hub_nonce = Some(challenge.hub_nonce);
                return Some(answer);
            }
            Ok(HubMessage::Signed(envelope)) => envelope,
            _ => return Some(answer),
        };
        if envelope.kind == grants_kind() {
            self.grant_pages = self.grant_pages.saturating_add(1);
            let losing = tap.losing_from.load(Ordering::SeqCst);
            if losing != 0 && self.grant_pages >= losing {
                return None;
            }
            tap.delivered.fetch_add(1, Ordering::SeqCst);
            return Some(answer);
        }
        if envelope.kind != welcome_kind() || !tap.before_pages.load(Ordering::SeqCst) {
            return Some(answer);
        }
        let (Some((agent_id, agent_nonce)), Some(hub_nonce), Some(exporter)) =
            (self.connect, self.hub_nonce, exporter)
        else {
            return Some(answer);
        };
        let Ok(mut welcome) = read_welcome(&envelope.payload) else {
            return Some(answer);
        };
        welcome.reads = ShapesRead::NONE;
        envelope.payload = welcome_payload(&welcome);
        // A hub whose keys or signing fail leaves its `Welcome` as it was,
        // which a step that needs a hub before pages then sees.
        let Ok(keys) = hub.keys().await else {
            return Some(answer);
        };
        let signed = SignedMessage::HubMessage {
            hub_key: *keys.key(),
            agent_id,
            agent_nonce,
            hub_nonce,
            binding: Binding::TlsExporter(exporter),
            sequence: envelope.seq,
            expires_at: envelope.expires_at,
            kind: &envelope.kind,
            payload: PayloadDigest::of(&envelope.payload),
        };
        let Ok(signature) = FakeSigning.sign(keys.seed(), &signed.to_bytes()) else {
            return Some(answer);
        };
        envelope.signature = signature;
        Some(hub_envelope_frame(&envelope))
    }
}
