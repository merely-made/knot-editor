use std::sync::{
    Arc,
    atomic::{AtomicBool, AtomicU64, Ordering},
    mpsc,
};
use identity::IdentityProvider;
use std::time::Duration;

pub trait BindingAuthority: eidetic::PayloadSealer + Send + Sync {
    fn custody_epoch(&self) -> Option<u64>;
    fn check_bound_status(&self) -> bool;
}

/// The person whose versions are kept. Signs with keys derived from their root.
pub trait Root: IdentityProvider + Send + Sync {
    /// Their public key while custody is unlocked.
    fn principal(&self) -> Option<[u8; 32]>;
}

pub fn advance_generation(host: &AtomicU64) -> u64 {
    let mut observed = host.load(Ordering::SeqCst);
    loop {
        if observed == 0 {
            return 0;
        }
        let next = observed.checked_add(1).unwrap_or(0);
        match host.compare_exchange(observed, next, Ordering::SeqCst, Ordering::SeqCst) {
            Ok(_) => return next,
            Err(current) => observed = current,
        }
    }
}

pub struct PublicationClaim {
    bound: Arc<BoundSealer>,
    epoch: u64,
}
impl PublicationClaim {
    pub fn epoch(&self) -> u64 {
        self.epoch
    }
    pub fn belongs_to(&self, bound: &Arc<BoundSealer>) -> bool {
        Arc::ptr_eq(&self.bound, bound)
    }
}

pub struct BoundSealer {
    authority: Arc<dyn BindingAuthority>,
    root_epoch: u64,
    host: Arc<AtomicU64>,
    host_epoch: u64,
    retired: AtomicBool,
}
impl BoundSealer {
    pub fn bind(
        authority: Arc<dyn BindingAuthority>,
        host: Arc<AtomicU64>,
    ) -> Result<Arc<Self>, &'static str> {
        let root_epoch = authority.custody_epoch().ok_or("custody unavailable")?;
        let host_epoch = host.load(Ordering::SeqCst);
        if host_epoch == 0
            || !authority.check_bound_status()
            || authority.custody_epoch() != Some(root_epoch)
            || host.load(Ordering::SeqCst) != host_epoch
        {
            return Err("custody binding changed");
        }
        Ok(Arc::new(Self {
            authority,
            root_epoch,
            host,
            host_epoch,
            retired: AtomicBool::new(false),
        }))
    }
    pub fn epoch(&self) -> Option<u64> {
        if self.retired.load(Ordering::SeqCst) {
            return None;
        }
        if self.host.load(Ordering::SeqCst) != self.host_epoch
            || self.authority.custody_epoch() != Some(self.root_epoch)
        {
            self.retire();
            return None;
        }
        Some(self.host_epoch)
    }
    pub fn claim(self: &Arc<Self>) -> Option<PublicationClaim> {
        let epoch = self.epoch()?;
        self.claim_epoch(epoch)?;
        Some(PublicationClaim {
            bound: self.clone(),
            epoch,
        })
    }
    fn claim_epoch(&self, epoch: u64) -> Option<u64> {
        self.retired
            .compare_exchange(false, false, Ordering::SeqCst, Ordering::SeqCst)
            .ok()
            .map(|_| epoch)
    }
    pub fn retire(&self) {
        if !self.retired.swap(true, Ordering::SeqCst) {
            let next = self.host_epoch.checked_add(1).unwrap_or(0);
            let _ = self.host.compare_exchange(
                self.host_epoch,
                next,
                Ordering::SeqCst,
                Ordering::SeqCst,
            );
        }
    }
    pub(crate) fn check_status(&self) -> bool {
        self.epoch().is_some() && self.authority.check_bound_status() && self.epoch().is_some()
    }
}
impl eidetic::PayloadSealer for BoundSealer {
    fn seal(
        &self,
        hash: &eidetic::Hash,
        bytes: &[u8],
    ) -> eidetic::Result<(Vec<u8>, eidetic::SealedBlobRef)> {
        let epoch = self
            .epoch()
            .ok_or_else(|| eidetic::Error::new("custody binding unavailable"))?;
        let result = self.authority.seal(hash, bytes).map_err(|error| {
            self.retire();
            error
        })?;
        if self.epoch() != Some(epoch) {
            return Err(eidetic::Error::new("custody binding changed"));
        }
        Ok(result)
    }
    fn unseal(
        &self,
        hash: &eidetic::Hash,
        marker: &eidetic::SealedBlobRef,
        bytes: &[u8],
    ) -> eidetic::Result<Vec<u8>> {
        let epoch = self
            .epoch()
            .ok_or_else(|| eidetic::Error::new("custody binding unavailable"))?;
        let mut clear = self
            .authority
            .unseal(hash, marker, bytes)
            .map_err(|error| {
                self.retire();
                error
            })?;
        if self.epoch() != Some(epoch) {
            clear.fill(0);
            return Err(eidetic::Error::new("custody binding changed"));
        }
        Ok(clear)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Event {
    Lost,
}
pub struct Watcher {
    stop: mpsc::Sender<()>,
    thread: Option<std::thread::JoinHandle<()>>,
}
impl Watcher {
    pub fn is_finished(&self) -> bool {
        self.thread
            .as_ref()
            .is_none_or(std::thread::JoinHandle::is_finished)
    }
    pub fn request_stop(&self) {
        let _ = self.stop.send(());
    }
    pub fn start(
        bound: Arc<BoundSealer>,
        wake: Arc<dyn Fn() + Send + Sync>,
    ) -> std::io::Result<(Self, mpsc::Receiver<Event>)> {
        let (stop, stopping) = mpsc::channel();
        let (tx, rx) = mpsc::channel();
        let thread = std::thread::Builder::new()
            .name("custody-watch".into())
            .spawn(move || {
                loop {
                    match stopping.recv_timeout(Duration::from_millis(250)) {
                        Ok(()) | Err(mpsc::RecvTimeoutError::Disconnected) => return,
                        Err(mpsc::RecvTimeoutError::Timeout) => {},
                    }
                    let healthy = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                        bound.check_status()
                    }))
                    .unwrap_or(false);
                    if !healthy {
                        bound.retire();
                        let _ = tx.send(Event::Lost);
                        wake();
                        return;
                    }
                }
            })?;
        Ok((
            Self {
                stop,
                thread: Some(thread),
            },
            rx,
        ))
    }
}
impl Drop for Watcher {
    fn drop(&mut self) {
        let _ = self.stop.send(());
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

