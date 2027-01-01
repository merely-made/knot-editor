//! A notebook home is not a file destination. Opening one changes the
//! composition owner and its relation view, not an open file or Save.
use crate::{
    knot_relations::KnotRelationView,
    workspace::{DesktopState, DesktopView},
};
use cambium::{button, el};
use cambium_genet_winit_host::HostWake;
use domain_store::{
    choices::{self, Location, Opening},
    places::{self, Event, Panel},
};
use knot_editor::{
    KNOT_APP_ID as APP,
    declaration::app_declaration,
    live_drafts::{self, Draft},
};
use ostiary::app_admission::configured_app_endpoint;
use std::{
    path::{Path, PathBuf},
    sync::{Arc, mpsc},
};
const WORKSPACE: &str = "composition";
pub type Context = (PathBuf, Option<Location>);
type Target = Arc<dyn knot_composition::retention::CompositionRetainPort>;
pub struct Notebook {
    pub target: Target,
    pub relations: KnotRelationView,
    pub location: Location,
}

/// # Errors
/// Refuse a missing history on a remembered open, and never reuse
/// another Mere's writer set or change a file's path.
pub fn open(root: &Path, at: Location, existing: bool) -> Result<Notebook, String> {
    let keys = || knot_editor::PersonalVaultKeys::from_djinn_in(at.persona, None, at.home);
    let authority = if existing {
        knot_editor::StartupUnlockedPersonalVault::open_existing_in(
            root, at.persona, at.home, keys,
        )?
    } else {
        let admitted = if at.is_personal() {
            knot_editor::KnotSettings::load(&knot_editor::knot_settings_path(root, at.persona))
                .map_err(|e| e.to_string())?
                .sync
                .map(|s| s.paired_writer_keys())
                .transpose()
                .map_err(|e| e.to_string())?
                .unwrap_or_default()
        } else {
            vec![]
        };
        knot_editor::StartupUnlockedPersonalVault::open(root, at.persona, keys()?, admitted)?
    };
    let relations = KnotRelationView::from_projection(
        &authority.relation_projection()?,
        authority.store().space_id(),
    )?;
    let port = authority
        .into_resident_source()?
        .composition_retention(knot_editor::CompositionGrant::new(
            2 * 1024 * 1024,
            knot_composition::MAX_ITEMS,
        ))
        .map_err(|e| e.to_string())?;
    let bound = knot_editor::KnotResidentCompositionPort::new(
        knot_capture::KnotPersonaDisplayV1 {
            stable_id: format!("persona:{}", at.persona.as_uuid()),
            label: if at.is_personal() {
                format!("Knot mere · {}", at.persona.as_uuid())
            } else {
                format!("Knot mere · {}", at.home.0)
            },
        },
        port,
    )
    .map_err(|e| e.to_string())?;
    choices::book(APP, at.persona).remember(Opening::Existing(WORKSPACE), at)?;
    Ok(Notebook {
        target: Arc::new(bound),
        relations,
        location: at,
    })
}

pub fn saved(persona: personae::PersonaId) -> Result<Location, String> {
    choices::workspace(APP, persona, WORKSPACE, None)
}

#[derive(Default)]
pub(crate) struct Meres {
    panel: Panel,
    draft: Draft,
    context: Option<Context>,
    wake: Option<HostWake>,
    waiting: Option<mpsc::Receiver<Result<Notebook, String>>>,
}

impl DesktopState {
    pub(crate) fn configure_meres(&mut self, context: Option<Context>, wake: HostWake) {
        self.meres.context = context;
        self.meres.wake = Some(wake.clone());
        self.meres.panel.set_wake(Arc::new(move || wake.wake()));
    }

    fn browse_meres(&mut self) {
        let active = self.meres.context.as_ref().and_then(|(_, a)| *a);
        let stamp = self.document().session().source_stamp();
        let focus = stamp
            .document
            .strip_prefix("knot://vault/")
            .and_then(|p| p.rsplit('/').next())
            .and_then(|id| uuid::Uuid::parse_str(id).ok())
            .map(|id| id.to_string());
        // The notebook app also has service routes. This reader needs only
        // notes; other domains require the trusted picker on this connection.
        use ostiary::declaration::{AppDeclaration, NamePattern};
        let reader = AppDeclaration {
            routes: vec![
                NamePattern::exact(knot_editor::declaration::RESERVOIR_ROUTE),
                NamePattern::exact("mere/notes"),
                NamePattern::prefix("mere/notes/"),
            ],
            ..Default::default()
        };
        self.meres.panel.open(
            APP,
            reader,
            configured_app_endpoint(),
            WORKSPACE,
            active,
            focus,
        );
    }

    fn choose_mere(&mut self, location: Location) -> Result<(), String> {
        let (root, active) = self
            .meres
            .context
            .as_ref()
            .ok_or("No notebook storage root available.")?;
        if active.is_some_and(|l| l.persona != location.persona) {
            return Err("Persona changed. Reopen the workspace.".into());
        }
        if self.composition.busy() || self.meres.waiting.is_some() {
            return Err("Wait until the notebook finishes its current request.".into());
        }
        if *active == Some(location) {
            return Ok(());
        }
        let wake = self.meres.wake.clone().ok_or("Window not ready")?;
        let root = root.clone();
        let (tx, rx) = mpsc::channel();
        std::thread::Builder::new()
            .name("open-notebook".into())
            .spawn(move || {
                let _ = tx.send(open(&root, location, false));
                wake.wake();
            })
            .map_err(|e| e.to_string())?;
        self.meres.waiting = Some(rx);
        self.message = Some("Opening the selected notebook…".into());
        Ok(())
    }

    pub(crate) fn meres_active(&self) -> bool {
        self.meres.panel.visible() || self.meres.draft.active() || self.meres.waiting.is_some()
    }

    pub(crate) fn poll_meres(&mut self) {
        self.meres.panel.poll();
        let editable = self.pack_target_unavailable().is_none();
        let mut draft = std::mem::take(&mut self.meres.draft);
        if draft.active() && draft.poll(self.document_mut(), editable) {
            self.refresh_readings();
        }
        self.meres.draft = draft;
        if self.composition.busy() {
            return;
        }
        let Some(rx) = &self.meres.waiting else {
            return;
        };
        let result = match rx.try_recv() {
            Ok(r) => r,
            Err(mpsc::TryRecvError::Empty) => return,
            Err(_) => Err("Opening the notebook was not confirmed.".into()),
        };
        self.meres.waiting = None;
        match result {
            Ok(book) => {
                if let (Some((_, active)), Some(wake)) =
                    (&mut self.meres.context, self.meres.wake.clone())
                {
                    *active = Some(book.location);
                    self.set_composition_targets(vec![book.target], wake);
                    self.set_knot_relation_view(Some(book.relations));
                    self.meres.panel.act(places::Action::Close);
                    self.message =
                        Some("Notebook opened. File saves still use their original paths.".into());
                }
            },
            Err(reason) => self.message = Some(reason),
        }
    }

    fn offer_selection(&mut self) -> Result<(), String> {
        if let Some(why) = self.pack_target_unavailable() {
            return Err(why.into());
        }
        let wake = self.meres.wake.clone().ok_or("Window not ready")?;
        let mut draft = std::mem::take(&mut self.meres.draft);
        let result = draft.share(
            self.document(),
            configured_app_endpoint(),
            APP,
            app_declaration(),
            Arc::new(move || wake.wake()),
        );
        self.meres.draft = draft;
        result
    }
}

pub(crate) fn view(state: &DesktopState) -> DesktopView {
    let m = &state.meres;
    let home = m.context.as_ref().and_then(|(_, a)| *a).map(|l| {
        m.panel
            .label(l)
            .map(str::to_owned)
            .unwrap_or_else(|| l.home.0.to_string())
    });
    let picker = if m.panel.visible() {
        places::view(&m.panel, |s: &mut DesktopState, a| {
            if let Some(Event::Open(at)) = s.meres.panel.act(a)
                && let Err(why) = s.choose_mere(at)
            {
                s.message = Some(why)
            }
        })
    } else {
        Box::new(button("Browse Meres", |s: &mut DesktopState, _| {
            s.browse_meres()
        })) as DesktopView
    };
    let share = (!m.draft.active()).then(|| {
        button("Offer selected text once", |s: &mut DesktopState, _| {
            if let Err(why) = s.offer_selection() {
                s.message = Some(why)
            }
        })
    });
    let review = live_drafts::view(&m.draft, |s: &mut DesktopState, a| {
        let mut draft = std::mem::take(&mut s.meres.draft);
        draft.act(a, s.document(), s.pack_target_unavailable().is_none());
        s.meres.draft = draft;
    });
    Box::new(
        el(
            "section",
            (
                home.map(|label| el("p", format!("Composition notebook: {label}"))),
                picker,
                share,
                review,
            ),
        )
        .attr("aria-label", "Notebooks and shared drafts"),
    )
}
