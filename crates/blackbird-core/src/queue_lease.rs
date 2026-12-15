//! Cooperates with the web scheduler via the same daemon-side lease.

use std::hash::{BuildHasher, Hasher, RandomState};
use std::time::{Duration, Instant};

use rtorrent_rpc::{Call, Client, Error, Value};

const OWNER: &str = "rstorrent.queue.owner";
const UNTIL: &str = "rstorrent.queue.until";
const CLAIM: &str = "rstorrent.queue.claim";
const TTL: i64 = 30;

fn call(method: &str, arguments: impl IntoIterator<Item = Value>) -> Call {
    Call::new(
        method,
        std::iter::once(Value::from("")).chain(arguments).collect(),
    )
}

// Kept in step with web/internal/engine/queue_lease.go. These are daemon
// commands, so checking and granting the lease happens in one operation.
fn install() -> Vec<Call> {
    [
        (OWNER, "string", Value::from("")),
        (UNTIL, "value", Value::Int(0)),
        ("rstorrent.queue.grant", "simple", Value::from(
            "rstorrent.queue.owner.set=$argument.0= ;rstorrent.queue.until.set=$argument.1=")),
        ("rstorrent.queue.expired", "simple", Value::from(
            "branch=((less,((rstorrent.queue.until)),((system.time)))),((rstorrent.queue.grant,(argument.0),(argument.1))),((false))")),
        (CLAIM, "simple", Value::from(
            "branch=((equal,((rstorrent.queue.owner)),((argument.0)))),((rstorrent.queue.grant,(argument.0),(argument.1))),((rstorrent.queue.expired,(argument.0),(argument.1)))")),
    ]
    .into_iter()
    .map(|(name, kind, initial)| call("method.insert", [name.into(), kind.into(), initial]))
    .collect()
}

pub(crate) struct Lease {
    local: String,
    observed: Option<(String, Instant)>,
    next_poll: Option<Instant>,
    wanted: bool,
    installed: bool,
}

impl Default for Lease {
    fn default() -> Self {
        Self {
            local: format!(
                "desktop:{}-{:016x}",
                std::process::id(),
                RandomState::new().build_hasher().finish()
            ),
            observed: None,
            next_poll: None,
            wanted: false,
            installed: false,
        }
    }
}

impl Lease {
    pub(crate) fn reset(&mut self) {
        self.next_poll = None;
        self.observed = None;
        self.installed = false;
    }

    pub(crate) fn other_owns(&self, now: Instant) -> bool {
        self.observed
            .as_ref()
            .is_some_and(|(owner, expires)| owner != &self.local && now < *expires)
    }

    pub(crate) fn owns(&self, now: Instant) -> bool {
        self.observed
            .as_ref()
            .is_some_and(|(owner, expires)| owner == &self.local && now < *expires)
    }

    pub(crate) async fn release(&mut self, client: &Client) -> Result<(), Error> {
        if self.owns(Instant::now()) {
            self.reset();
            client
                .run(&call(CLAIM, [self.local.as_str().into(), Value::Int(0)]))
                .await?;
        }
        Ok(())
    }

    pub(crate) async fn refresh(
        &mut self,
        client: &Client,
        want: bool,
        now: Instant,
    ) -> Result<(), Error> {
        if self.wanted == want && self.next_poll.is_some_and(|next| now < next) {
            return Ok(());
        }
        self.next_poll = Some(now + Duration::from_secs(5));
        self.wanted = want;
        self.observed = None;
        if want && !self.installed {
            // Duplicate names are normal when reconnecting or joining another client.
            client.multicall(&install()).await?;
        }
        let mut calls = vec![call("system.time", []), call(OWNER, []), call(UNTIL, [])];
        if want {
            let clock = client.run(&calls[0]).await?;
            let clock = clock
                .as_i64()
                .ok_or_else(|| Error::Decode("invalid queue lease clock".into()))?;
            calls.insert(
                0,
                call(CLAIM, [self.local.as_str().into(), Value::Int(clock + TTL)]),
            );
        }
        let mut results = client.multicall(&calls).await?.into_iter();
        let missing = || Error::Decode("incomplete queue lease reply".into());
        if want {
            self.installed = false;
            results.next().ok_or_else(missing)??;
            self.installed = true;
        }
        let time = results.next().ok_or_else(missing)??;
        let owner = results.next().ok_or_else(missing)?;
        let until = results.next().ok_or_else(missing)?;
        if !want && (owner.is_err() || until.is_err()) {
            return Ok(()); // No one has installed a queue on this daemon.
        }
        if let (Some(t), Some(owner), Some(until)) =
            (time.as_i64(), owner?.as_str(), until?.as_i64())
            && !owner.is_empty()
            && until > t
        {
            self.observed = Some((
                owner.into(),
                now + Duration::from_secs((until - t).min(TTL) as u64),
            ));
        }
        Ok(())
    }
}
