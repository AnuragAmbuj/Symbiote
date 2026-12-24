//! Scoped, non-PTY inter-pane and inter-tab message bus owned by `symd`.
//!
//! Safety guarantees:
//! - Messages live strictly in daemon memory (never injected into PTY stdin).
//! - Each spawned pane receives a unique `SYMBIOTE_BUS_TOKEN` so senders cannot
//!   spoof another pane's identity.
//! - Same-space scoping is enforced by the daemon before enqueuing messages.
//! - Bounded queues, payload size caps, TTL expiration, and per-pane rate
//!   limits prevent runaway agents or slow consumers from degrading `symd`.

use std::collections::{HashMap, VecDeque};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::Serialize;
use sym_protocol::PaneId;

pub const MAX_PAYLOAD_BYTES: usize = 256 * 1024;
pub const MAX_QUEUE_PER_PANE: usize = 128;
pub const DEFAULT_TTL_SECS: u64 = 300;
const RATE_WINDOW_SECS: u64 = 10;
const MAX_RATE_PER_WINDOW: usize = 60;

/// One structured envelope stored on the daemon message bus.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct BusMessage {
    pub id: String,
    pub from_pane: Option<String>,
    pub to_pane: String,
    pub topic: String,
    pub payload: String,
    pub created_at: u64,
    pub expires_at: u64,
}

#[derive(Default)]
pub struct MessageBus {
    seq: u64,
    tokens: HashMap<PaneId, String>,
    queues: HashMap<PaneId, VecDeque<BusMessage>>,
    rate_windows: HashMap<PaneId, VecDeque<u64>>,
}

impl MessageBus {
    pub fn new() -> Self {
        Self::default()
    }

    /// Generate and store a bearer token for a newly spawned pane.
    pub fn register_pane(&mut self, pane_id: &PaneId) -> String {
        let token = generate_token(pane_id, self.next_seq());
        self.tokens.insert(pane_id.clone(), token.clone());
        token
    }

    /// Clean up token, queue, and rate tracking when a pane closes.
    pub fn remove_pane(&mut self, pane_id: &PaneId) {
        self.tokens.remove(pane_id);
        self.queues.remove(pane_id);
        self.rate_windows.remove(pane_id);
    }

    /// Verify a presented sender token matches `from_pane`.
    /// When `token` is `None`, callers must be trusted direct socket clients
    /// (e.g. orchestrator MCP/CLI outside a pane).
    pub fn verify_sender(&self, from_pane: Option<&PaneId>, token: Option<&str>) -> Result<(), String> {
        let Some(tok) = token.filter(|t| !t.is_empty()) else {
            return Ok(());
        };
        let Some(sender) = from_pane else {
            return Err("bus token provided without sender pane id".to_string());
        };
        match self.tokens.get(sender) {
            Some(expected) if constant_time_eq(expected.as_bytes(), tok.as_bytes()) => Ok(()),
            _ => Err(format!("invalid SYMBIOTE_BUS_TOKEN for pane `{sender}`")),
        }
    }

    /// Deliver a message directly to `to_pane`'s mailbox.
    pub fn send(
        &mut self,
        from_pane: Option<&PaneId>,
        to_pane: &PaneId,
        topic: String,
        payload: String,
        ttl_secs: Option<u64>,
    ) -> Result<BusMessage, String> {
        if topic.trim().is_empty() {
            return Err("message topic cannot be empty".to_string());
        }
        if payload.len() > MAX_PAYLOAD_BYTES {
            return Err(format!(
                "message payload exceeds limit ({} > {MAX_PAYLOAD_BYTES} bytes)",
                payload.len()
            ));
        }
        let now = now_secs();
        if let Some(sender) = from_pane {
            self.check_rate(sender, now)?;
        }
        let msg = BusMessage {
            id: format!("msg-{}", self.next_seq()),
            from_pane: from_pane.map(|p| p.0.clone()),
            to_pane: to_pane.0.clone(),
            topic,
            payload,
            created_at: now,
            expires_at: now + ttl_secs.unwrap_or(DEFAULT_TTL_SECS).max(1),
        };
        self.push_to_queue(to_pane, msg.clone(), now);
        Ok(msg)
    }

    /// Fan-out a message to every target pane in `targets` (excluding sender).
    pub fn publish(
        &mut self,
        from_pane: Option<&PaneId>,
        targets: &[PaneId],
        channel: String,
        payload: String,
        ttl_secs: Option<u64>,
    ) -> Result<Vec<BusMessage>, String> {
        if channel.trim().is_empty() {
            return Err("channel name cannot be empty".to_string());
        }
        if payload.len() > MAX_PAYLOAD_BYTES {
            return Err(format!(
                "message payload exceeds limit ({} > {MAX_PAYLOAD_BYTES} bytes)",
                payload.len()
            ));
        }
        let now = now_secs();
        if let Some(sender) = from_pane {
            self.check_rate(sender, now)?;
        }
        let ttl = ttl_secs.unwrap_or(DEFAULT_TTL_SECS).max(1);
        let mut delivered = Vec::new();
        for target in targets {
            if from_pane == Some(target) {
                continue;
            }
            let msg = BusMessage {
                id: format!("msg-{}", self.next_seq()),
                from_pane: from_pane.map(|p| p.0.clone()),
                to_pane: target.0.clone(),
                topic: channel.clone(),
                payload: payload.clone(),
                created_at: now,
                expires_at: now + ttl,
            };
            self.push_to_queue(target, msg.clone(), now);
            delivered.push(msg);
        }
        Ok(delivered)
    }

    /// Pop up to `limit` non-expired messages matching optional `topic` from `pane`'s mailbox.
    pub fn recv(
        &mut self,
        pane_id: &PaneId,
        topic: Option<&str>,
        limit: usize,
    ) -> Vec<BusMessage> {
        let now = now_secs();
        let Some(q) = self.queues.get_mut(pane_id) else {
            return Vec::new();
        };
        q.retain(|m| m.expires_at > now);
        let max = limit.clamp(1, MAX_QUEUE_PER_PANE);
        let filter = topic.map(str::trim).filter(|s| !s.is_empty());
        let mut taken = Vec::new();
        let mut remaining = VecDeque::new();
        while let Some(msg) = q.pop_front() {
            let matches = filter.is_none_or(|t| msg.topic == t);
            if matches && taken.len() < max {
                taken.push(msg);
            } else {
                remaining.push_back(msg);
            }
        }
        *q = remaining;
        taken
    }

    /// Non-destructive audit view of queued non-expired messages.
    pub fn list(&mut self, pane_filter: Option<&PaneId>) -> Vec<BusMessage> {
        let now = now_secs();
        let mut out = Vec::new();
        for (pid, q) in &mut self.queues {
            q.retain(|m| m.expires_at > now);
            if pane_filter.is_some_and(|f| f != pid) {
                continue;
            }
            out.extend(q.iter().cloned());
        }
        out.sort_by_key(|m| (m.created_at, m.id.clone()));
        out
    }

    fn next_seq(&mut self) -> u64 {
        self.seq += 1;
        self.seq
    }

    fn check_rate(&mut self, sender: &PaneId, now: u64) -> Result<(), String> {
        let w = self.rate_windows.entry(sender.clone()).or_default();
        while w
            .front()
            .is_some_and(|&ts| now.saturating_sub(ts) >= RATE_WINDOW_SECS)
        {
            w.pop_front();
        }
        if w.len() >= MAX_RATE_PER_WINDOW {
            return Err(format!(
                "rate limit exceeded for pane `{sender}` ({MAX_RATE_PER_WINDOW} msgs / {RATE_WINDOW_SECS}s)"
            ));
        }
        w.push_back(now);
        Ok(())
    }

    fn push_to_queue(&mut self, target: &PaneId, msg: BusMessage, now: u64) {
        let q = self.queues.entry(target.clone()).or_default();
        q.retain(|m| m.expires_at > now);
        while q.len() >= MAX_QUEUE_PER_PANE {
            q.pop_front();
        }
        q.push_back(msg);
    }
}

fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn generate_token(pane_id: &PaneId, seq: u64) -> String {
    use std::collections::hash_map::RandomState;
    use std::hash::{BuildHasher, Hasher};

    let a = RandomState::new().build_hasher();
    let b = RandomState::new().build_hasher();
    let mut ha = a;
    ha.write(pane_id.0.as_bytes());
    ha.write_u64(seq);
    let mut hb = b;
    hb.write_u64(now_secs());
    hb.write_u64(std::process::id() as u64);
    format!("{:016x}{:016x}", ha.finish(), hb.finish())
}

fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (x, y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn send_recv_and_topic_filter() {
        let mut bus = MessageBus::new();
        let p1 = PaneId("pane-1".into());
        let p2 = PaneId("pane-2".into());
        let tok1 = bus.register_pane(&p1);
        assert!(bus.verify_sender(Some(&p1), Some(&tok1)).is_ok());
        assert!(bus.verify_sender(Some(&p1), Some("wrong")).is_err());

        bus.send(Some(&p1), &p2, "build".into(), "ok".into(), None)
            .unwrap();
        bus.send(Some(&p1), &p2, "lint".into(), "clean".into(), None)
            .unwrap();

        let only_build = bus.recv(&p2, Some("build"), 10);
        assert_eq!(only_build.len(), 1);
        assert_eq!(only_build[0].payload, "ok");

        let rest = bus.recv(&p2, None, 10);
        assert_eq!(rest.len(), 1);
        assert_eq!(rest[0].topic, "lint");
        assert!(bus.recv(&p2, None, 10).is_empty());
    }

    #[test]
    fn publish_fans_out_and_skips_sender() {
        let mut bus = MessageBus::new();
        let p1 = PaneId("pane-1".into());
        let p2 = PaneId("pane-2".into());
        let p3 = PaneId("pane-3".into());
        let sent = bus
            .publish(
                Some(&p1),
                &[p1.clone(), p2.clone(), p3.clone()],
                "db:ready".into(),
                "5432".into(),
                None,
            )
            .unwrap();
        assert_eq!(sent.len(), 2);
        assert!(bus.recv(&p1, None, 10).is_empty());
        assert_eq!(bus.recv(&p2, Some("db:ready"), 10)[0].payload, "5432");
        assert_eq!(bus.recv(&p3, Some("db:ready"), 10)[0].payload, "5432");
    }

    #[test]
    fn enforces_payload_limit_and_rate_limit() {
        let mut bus = MessageBus::new();
        let p1 = PaneId("pane-1".into());
        let p2 = PaneId("pane-2".into());
        let big = "x".repeat(MAX_PAYLOAD_BYTES + 1);
        assert!(bus.send(Some(&p1), &p2, "t".into(), big, None).is_err());

        for i in 0..MAX_RATE_PER_WINDOW {
            bus.send(Some(&p1), &p2, "t".into(), i.to_string(), None)
                .unwrap();
        }
        assert!(bus.send(Some(&p1), &p2, "t".into(), "over".into(), None).is_err());
    }

    #[test]
    fn list_is_non_destructive() {
        let mut bus = MessageBus::new();
        let p1 = PaneId("pane-1".into());
        let p2 = PaneId("pane-2".into());
        bus.send(Some(&p1), &p2, "sync".into(), "ping".into(), None)
            .unwrap();
        assert_eq!(bus.list(Some(&p2)).len(), 1);
        assert_eq!(bus.list(Some(&p2)).len(), 1);
        assert_eq!(bus.recv(&p2, None, 10).len(), 1);
    }

    #[test]
    fn expired_messages_are_pruned_on_list_and_recv() {
        let mut bus = MessageBus::new();
        let p1 = PaneId("pane-1".into());
        let p2 = PaneId("pane-2".into());
        let past = BusMessage {
            id: "msg-expired".into(),
            from_pane: Some(p1.0.clone()),
            to_pane: p2.0.clone(),
            topic: "old".into(),
            payload: "stale".into(),
            created_at: 1,
            expires_at: 2,
        };
        bus.queues.entry(p2.clone()).or_default().push_back(past);
        assert!(bus.list(Some(&p2)).is_empty());
        assert!(bus.recv(&p2, None, 10).is_empty());
    }

    #[test]
    fn queue_evicts_oldest_when_full() {
        let mut bus = MessageBus::new();
        let p2 = PaneId("pane-2".into());
        for i in 0..(MAX_QUEUE_PER_PANE + 5) {
            bus.send(None, &p2, "stream".into(), i.to_string(), None)
                .unwrap();
        }
        let msgs = bus.recv(&p2, None, MAX_QUEUE_PER_PANE);
        assert_eq!(msgs.len(), MAX_QUEUE_PER_PANE);
        assert_eq!(msgs[0].payload, "5");
        assert_eq!(msgs[MAX_QUEUE_PER_PANE - 1].payload, (MAX_QUEUE_PER_PANE + 4).to_string());
    }

    #[test]
    fn remove_pane_revokes_token_and_clears_queue() {
        let mut bus = MessageBus::new();
        let p1 = PaneId("pane-1".into());
        let p2 = PaneId("pane-2".into());
        let tok1 = bus.register_pane(&p1);
        bus.send(Some(&p1), &p2, "t".into(), "hi".into(), None)
            .unwrap();
        bus.remove_pane(&p1);
        bus.remove_pane(&p2);
        assert!(bus.verify_sender(Some(&p1), Some(&tok1)).is_err());
        assert!(bus.recv(&p2, None, 10).is_empty());
    }

    #[test]
    fn rejects_empty_topic_channel_and_orphan_token() {
        let mut bus = MessageBus::new();
        let p1 = PaneId("pane-1".into());
        let p2 = PaneId("pane-2".into());
        assert!(bus.send(Some(&p1), &p2, "   ".into(), "x".into(), None).is_err());
        assert!(
            bus.publish(Some(&p1), &[p2.clone()], "".into(), "x".into(), None)
                .is_err()
        );
        assert!(bus.verify_sender(None, Some("abc")).is_err());
    }
}
