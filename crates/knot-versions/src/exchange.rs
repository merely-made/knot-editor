//! Carries kept versions and releases between this device and the person's paired devices.
use super::*;
use pandect::document::history::{
    self, COMMAND, Command, Contents, Entry, Kept, LIST_SCHEMA, Listed, PIECE, Piece, ROUTE, Released,
    SESSION,
};
use std::{sync::mpsc, time::Duration};

const STEP: Duration = Duration::from_secs(30);
const EVERY: Duration = Duration::from_secs(60);

/// What one pass moved, and what is recorded elsewhere but not readable here yet.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Exchange {
    pub received: usize,
    pub sent: usize,
    pub waiting: usize,
    pub notice: Option<String>,
}

impl Exchange {
    pub fn line(&self) -> Option<String> {
        match (&self.notice, self.waiting) {
            (None, 0) => None,
            (None, 1) => Some("1 version kept on another device is not here yet".into()),
            (None, n) => Some(format!("{n} versions kept on other devices are not here yet")),
            (Some(reason), 0) => Some(format!("Not syncing with your other devices: {reason}")),
            (Some(reason), n) => Some(format!("{n} versions are not here yet: {reason}")),
        }
    }
}

pub(super) trait Lane {
    async fn list(&mut self) -> Result<Vec<Listed>, String>;
    async fn body(&mut self, piece: Piece) -> Result<Vec<u8>, String>;
    async fn send(&mut self, command: Command) -> Result<(), String>;
}

struct Resident(crate::resident::ResidentRoute);

async fn step<T>(work: impl Future<Output = Result<T, String>>) -> Result<T, String> {
    tokio::time::timeout(STEP, work)
        .await
        .map_err(|_| "the private history lane did not respond".to_owned())?
}

impl Lane for Resident {
    async fn list(&mut self) -> Result<Vec<Listed>, String> {
        let records = step(self.0.records()).await?;
        let (header, rows) = records.split_first().ok_or("history list has no header")?;
        let (schema, count): (String, u64) = history::unpack(header)?;
        if schema != LIST_SCHEMA || count != rows.len() as u64 {
            return Err("unsupported history list".into());
        }
        rows.iter().map(|row| history::unpack(row)).collect()
    }
    async fn body(&mut self, piece: Piece) -> Result<Vec<u8>, String> {
        let resource = chirograph::ContentHash::from_hex(&blake3::Hash::from_bytes(piece).to_hex())
            .map_err(err)?;
        step(self.0.resource(resource)).await
    }
    async fn send(&mut self, command: Command) -> Result<(), String> {
        let payload = history::pack(&(COMMAND, command))?;
        step(self.0.act(COMMAND, payload)).await
    }
}

/// One pass. Safe to repeat or interrupt: every record is named by its signed event.
pub(super) async fn exchange(keys: &Keys, lane: &mut impl Lane) -> Result<Exchange, String> {
    let listed = lane.list().await?;
    let machines = keys.machines()?;
    let held = keys.journal()?.held()?;
    // What was taken while its machine was listed stays taken once that machine is gone.
    let mut taken = BTreeMap::new();
    for kept in &held {
        let released = keys.journal()?.release_of(kept)?.is_some();
        taken.insert(kept.event.request.id, (kept.event.event()?, released));
    }
    let mut releases: BTreeMap<Uuid, Vec<Released>> = BTreeMap::new();
    let mut known: BTreeMap<Uuid, (&Kept, &Contents, bool)> = BTreeMap::new();
    for row in &listed {
        let checked = match &row.entry {
            Entry::Released(release) => {
                match taken.get(&release.request) == Some(&(release.retained, true)) {
                    true => Ok(()),
                    false => keys.check_release(&machines, release),
                }
            },
            Entry::Kept { kept, .. } => match taken.get(&kept.event.request.id) {
                Some((event, _)) if kept.event.event().as_ref() == Ok(event) => Ok(()),
                _ => keys.check_kept(&machines, kept),
            },
        };
        match (&row.entry, checked) {
            (Entry::Released(release), Ok(())) => {
                releases.entry(release.request).or_default().push(release.clone());
            },
            (Entry::Kept { kept, contents }, Ok(())) => {
                known.insert(kept.event.request.id, (kept, contents, row.held_here));
            },
            (_, Err(reason)) => {
                tracing::warn!(%reason, "a history record no listed machine signed was ignored");
            },
        }
    }
    let gone = |kept: &Kept| {
        let event = kept.event.event().ok();
        releases
            .get(&kept.event.request.id)
            .is_some_and(|held| held.iter().any(|r| Some(r.retained) == event))
    };

    let mut done = Exchange::default();
    let mut offers = Vec::new();
    let mut retired = Vec::new();
    for kept in &held {
        let id = kept.event.request.id;
        let journal = keys.journal()?;
        match journal.release_of(kept)? {
            Some(release) if known.contains_key(&id) && !gone(kept) => retired.push(release),
            Some(_) => {},
            None if gone(kept) => journal.release(id)?,
            None if known.get(&id).is_some_and(|(.., here)| *here) => {},
            None => offers.push(kept),
        }
    }
    for release in retired {
        lane.send(Command::Release(keys.portable_release(release)?)).await?;
        done.sent += 1;
    }

    for (id, (kept, contents, _)) in &known {
        if taken.contains_key(id) || gone(kept) {
            continue;
        }
        match receive(keys, lane, kept, contents).await {
            Ok(()) => done.received += 1,
            Err(reason) => {
                done.waiting += 1;
                done.notice = Some(reason);
            },
        }
    }
    for kept in offers {
        let (parts, contents) = keys.journal()?.members(kept)?;
        if !contents.dependencies.is_empty() {
            done.notice = Some("a version that needs other bundles stays on this device".into());
            continue;
        }
        for bytes in parts.values().flat_map(|part| part.bytes.chunks(PIECE)) {
            lane.send(Command::Body(bytes.to_vec())).await?;
        }
        lane.send(Command::Keep {
            kept: keys.portable_kept(kept)?,
            contents,
        })
        .await?;
        done.sent += 1;
    }
    Ok(done)
}

async fn receive(
    keys: &Keys,
    lane: &mut impl Lane,
    kept: &Kept,
    contents: &Contents,
) -> Result<(), String> {
    let mut bodies = BTreeMap::new();
    for piece in contents.pieces() {
        bodies.insert(piece, lane.body(piece).await?);
    }
    let parts = contents.assemble(|piece| bodies.get(&piece).cloned())?;
    keys.adopt(kept, contents, parts)
}

fn pass(keys: &Keys, app: &crate::resident::App) -> Result<Exchange, String> {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(err)?;
    runtime.block_on(async {
        let route = crate::resident::ResidentRoute::connect(app, ROUTE, SESSION);
        exchange(keys, &mut Resident(step(route).await?)).await
    })
}

impl Versions {
    /// Runs passes until this session's keys are replaced or locked.
    pub(super) fn follow_devices(&self, keys: Keys, app: crate::resident::App) {
        let (nudge, wake) = mpsc::channel();
        let Ok(mut state) = self.0.lock() else { return };
        state.nudge = Some(nudge);
        drop(state);
        let inner = Arc::downgrade(&self.0);
        let started = std::thread::Builder::new()
            .name("document-history-sync".into())
            .spawn(move || {
                loop {
                    let outcome = pass(&keys, &app).unwrap_or_else(|reason| Exchange {
                        notice: Some(reason),
                        ..Default::default()
                    });
                    let Some(inner) = inner.upgrade() else { return };
                    if let Ok(mut state) = inner.lock()
                        && state.keys.as_ref().is_some_and(|k| k.same_session(&keys))
                    {
                        state.exchange = Some(outcome);
                    }
                    drop(inner);
                    match wake.recv_timeout(EVERY) {
                        Err(mpsc::RecvTimeoutError::Disconnected) => return,
                        _ => while wake.try_recv().is_ok() {},
                    }
                }
            });
        if let Err(error) = started {
            tracing::warn!(%error, "document history sync could not start");
        }
    }

    pub(super) fn nudge(&self) {
        if let Ok(state) = self.0.lock()
            && let Some(nudge) = &state.nudge
        {
            let _ = nudge.send(());
        }
    }

    pub fn exchanged(&self) -> Option<String> {
        self.0.lock().ok()?.exchange.as_ref()?.line()
    }
}

#[cfg(test)]
pub(crate) mod tests;
