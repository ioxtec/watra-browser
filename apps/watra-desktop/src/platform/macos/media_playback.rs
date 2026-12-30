use super::pdf_reading::PdfReading;
use crate::{
    media_playback::{MediaAction, MediaCard, MediaPlayback},
    renderer_host::{PdfCard, PdfPage, PdfStep},
};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use cef::rc::Rc as _;
use cef::{
    Browser, CefString, DevToolsMessageObserver, ImplBrowser, ImplBrowserHost,
    ImplDevToolsMessageObserver, ImplFrame, Registration, WrapDevToolsMessageObserver,
};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    cell::{Cell, RefCell},
    collections::HashMap,
    rc::Rc,
    sync::{
        Arc,
        atomic::{AtomicU32, Ordering},
    },
};

const WORLD: &str = "watra-media-playback";
const BINDING: &str = "watraMediaPlayback";
const ARTWORK_EDGE: u32 = 32;
const ARTWORK_BYTES: usize = (ARTWORK_EDGE * ARTWORK_EDGE * 4) as usize;
const SCRIPT: &str = concat!(
    include_str!("media_playback.js"),
    include_str!("pdf_page.js"),
    include_str!("article_progress.js"),
    include_str!("toolbar_color.js")
);

#[derive(Default)]
struct PlayerState {
    root: Target,
    frames: HashMap<String, Target>,
    next_order: u64,
}

#[derive(Default)]
struct Target {
    parent: Option<String>,
    contexts: HashMap<i64, Context>,
}

struct Context {
    unique_id: String,
    player: Option<Player>,
    main_pdf: bool,
    pdf_page: Option<PdfPage>,
    article_progress: Option<u8>,
    toolbar_color: Option<u32>,
}

struct Player {
    report: Rc<MediaReport>,
    artwork: Option<Arc<gpui::RenderImage>>,
    order: u64,
}

#[derive(Deserialize, Eq, PartialEq)]
struct MediaReport {
    #[serde(flatten)]
    playback: MediaPlayback,
    title: Option<String>,
    artist: Option<String>,
    artwork: Option<String>,
}

impl MediaReport {
    fn sanitize_labels(&mut self) {
        self.title = label(self.title.take(), 120);
        self.artist = label(self.artist.take(), 80);
    }
}

fn label(value: Option<String>, max_chars: usize) -> Option<String> {
    let value = value?;
    let text: String = value
        .trim()
        .chars()
        .filter_map(|character| match character {
            whitespace if whitespace.is_whitespace() => Some(' '),
            '\u{061c}'
            | '\u{200e}'
            | '\u{200f}'
            | '\u{202a}'..='\u{202e}'
            | '\u{2066}'..='\u{2069}' => None,
            control if control.is_control() => None,
            visible => Some(visible),
        })
        .take(max_chars)
        .collect();
    let text = text.trim();
    (!text.is_empty()).then(|| text.to_owned())
}

fn decode_artwork(value: &str) -> Option<Arc<gpui::RenderImage>> {
    if value.len() != ARTWORK_BYTES.div_ceil(3) * 4 {
        return None;
    }
    let mut pixels = STANDARD.decode(value).ok()?;
    if pixels.len() != ARTWORK_BYTES {
        return None;
    }
    for pixel in pixels.as_chunks_mut::<4>().0 {
        pixel.swap(0, 2);
    }
    let image = image::RgbaImage::from_raw(ARTWORK_EDGE, ARTWORK_EDGE, pixels)?;
    Some(Arc::new(gpui::RenderImage::new([image::Frame::new(image)])))
}

impl PlayerState {
    fn target_mut(&mut self, session: Option<&str>) -> Option<&mut Target> {
        match session {
            Some(session) => self.frames.get_mut(session),
            None => Some(&mut self.root),
        }
    }

    fn targets(&self) -> impl Iterator<Item = (Option<&str>, &Target)> {
        std::iter::once((None, &self.root)).chain(
            self.frames
                .iter()
                .map(|(id, target)| (Some(id.as_str()), target)),
        )
    }

    fn selected(&self) -> Option<(Option<&str>, &str, &Player)> {
        self.targets()
            .flat_map(|(session, target)| {
                target.contexts.values().filter_map(move |context| {
                    Some((
                        session,
                        context.unique_id.as_str(),
                        context.player.as_ref()?,
                    ))
                })
            })
            .max_by_key(|(_, _, player)| (player.report.playback.playing, player.order))
    }

    fn visible(&self) -> Option<(u64, Rc<MediaReport>, Option<gpui::ImageId>)> {
        self.selected().map(|(_, _, player)| {
            (
                player.order,
                player.report.clone(),
                player.artwork.as_ref().map(|image| image.id),
            )
        })
    }

    fn pdf_viewer(&self) -> Option<(Option<&str>, &str, PdfPage)> {
        if !self.root.contexts.values().any(|context| context.main_pdf) {
            return None;
        }
        let mut viewers = self.targets().flat_map(|(session, target)| {
            target.contexts.values().filter_map(move |context| {
                Some((session, context.unique_id.as_str(), context.pdf_page?))
            })
        });
        let viewer = viewers.next()?;
        // The viewer may create extra contexts. Suppress ambiguous reports.
        viewers.next().is_none().then_some(viewer)
    }

    fn visible_pdf(&self) -> Option<(String, PdfPage)> {
        let (_, document, page) = self.pdf_viewer()?;
        Some((document.to_owned(), page))
    }

    fn toolbar_color(&self) -> Option<u32> {
        let mut colors = self
            .root
            .contexts
            .values()
            .filter_map(|context| context.toolbar_color);
        let color = colors.next()?;
        colors.next().is_none().then_some(color)
    }

    fn article_progress(&self) -> Option<u8> {
        let mut reports = self
            .root
            .contexts
            .values()
            .filter_map(|context| context.article_progress);
        let progress = reports.next()?;
        reports.next().is_none().then_some(progress)
    }

    fn detach(&mut self, parent: Option<&str>, session: &str) {
        if self
            .frames
            .get(session)
            .is_none_or(|target| target.parent.as_deref() != parent)
        {
            return;
        }
        let mut detached = vec![session.to_owned()];
        while let Some(session) = detached.pop() {
            self.frames.remove(&session);
            detached.extend(
                self.frames
                    .iter()
                    .filter(|(_, target)| target.parent.as_deref() == Some(&session))
                    .map(|(id, _)| id.clone()),
            );
        }
    }

    fn runtime_event(&mut self, session: Option<&str>, method: &str, params: &Value) -> Option<()> {
        match method {
            "Runtime.executionContextCreated" => {
                let context = &params["context"];
                if context["name"].as_str()? == WORLD
                    && context["auxData"]["isDefault"].as_bool() == Some(false)
                {
                    self.target_mut(session)?.contexts.insert(
                        context["id"].as_i64()?,
                        Context {
                            unique_id: context["uniqueId"].as_str()?.to_owned(),
                            player: None,
                            main_pdf: false,
                            pdf_page: None,
                            article_progress: None,
                            toolbar_color: None,
                        },
                    );
                }
            }
            "Runtime.executionContextDestroyed" => {
                let id = params["executionContextId"].as_i64()?;
                let target = self.target_mut(session)?;
                if let Some(unique) = params["executionContextUniqueId"].as_str()
                    && target.contexts.get(&id)?.unique_id != unique
                {
                    return None;
                }
                target.contexts.remove(&id);
            }
            "Runtime.executionContextsCleared" => self.target_mut(session)?.contexts.clear(),
            "Runtime.bindingCalled" => {
                if params["name"].as_str()? != BINDING {
                    return None;
                }
                let id = params["executionContextId"].as_i64()?;
                let payload = params["payload"].as_str()?;
                if let Some(hex) = payload.strip_prefix("toolbar:") {
                    if session.is_some()
                        || hex.len() != 6
                        || !hex.bytes().all(|c| c.is_ascii_hexdigit())
                    {
                        return None;
                    }
                    self.root.contexts.get_mut(&id)?.toolbar_color =
                        Some(u32::from_str_radix(hex, 16).ok()?);
                    return Some(());
                }
                if let Some(progress) = payload.strip_prefix("reading:") {
                    if session.is_some() {
                        return None;
                    }
                    let context = self.root.contexts.get_mut(&id)?;
                    if progress == "clear" {
                        context.article_progress = None;
                    } else {
                        let percent: u8 = progress.parse().ok()?;
                        if percent <= 100 {
                            context.article_progress = Some(percent);
                        }
                    }
                    return Some(());
                }
                if let Some(pdf) = payload.strip_prefix("pdf:") {
                    let context = self.target_mut(session)?.contexts.get_mut(&id)?;
                    if session.is_none() && matches!(pdf, "main" | "other") {
                        context.main_pdf = pdf == "main";
                    } else if pdf == "clear" {
                        context.pdf_page = None;
                    } else if let Some((page, total)) = pdf.split_once('/') {
                        let (page, total) = (page.parse().ok()?, total.parse().ok()?);
                        if page > 0 && page <= total {
                            context.pdf_page = Some(PdfPage { page, total });
                        }
                    }
                    return Some(());
                }
                let mut report: Option<MediaReport> = serde_json::from_str(payload).ok()?;
                if let Some(report) = &mut report {
                    if report.playback.volume > 100 {
                        return None;
                    }
                    report.sanitize_labels();
                }
                let previous = self
                    .target_mut(session)?
                    .contexts
                    .get_mut(&id)?
                    .player
                    .take();
                let player = report.map(|mut report| {
                    let playback = report.playback;
                    let order = match previous.as_ref() {
                        Some(old)
                            if old.report.playback.player == playback.player
                                && (old.report.playback.playing || !playback.playing) =>
                        {
                            old.order
                        }
                        _ => {
                            self.next_order += 1;
                            self.next_order
                        }
                    };
                    let artwork = match report.artwork.take() {
                        // An omitted field retains the current image. An empty field clears it.
                        Some(value) => decode_artwork(&value),
                        None => previous.and_then(|player| player.artwork),
                    };
                    Player {
                        report: Rc::new(report),
                        artwork,
                        order,
                    }
                });
                self.target_mut(session)?.contexts.get_mut(&id)?.player = player;
            }
            _ => {}
        }
        Some(())
    }
}

fn document_url(browser: &Browser) -> Option<String> {
    Some(CefString::from(&browser.main_frame()?.url()).to_string())
}

pub(super) struct MediaMonitor {
    state: Rc<RefCell<PlayerState>>,
    _registration: Registration,
}

impl MediaMonitor {
    pub(super) fn start(
        browser: &Browser,
        dirty: Rc<Cell<bool>>,
        pdf_reading: Rc<PdfReading>,
    ) -> Option<Self> {
        let state = Rc::new(RefCell::new(PlayerState::default()));
        let mut observer = MediaObserver::new(state.clone(), dirty, pdf_reading);
        let registration = watra_engine_cef::install_isolated_document_binding(
            browser,
            &mut observer,
            WORLD,
            BINDING,
            SCRIPT,
        )?;
        attach_frames(browser, None);
        Some(Self {
            state,
            _registration: registration,
        })
    }

    pub(super) fn snapshot(&self) -> Option<MediaCard> {
        let state = self.state.borrow();
        let (_, document, player) = state.selected()?;
        Some(MediaCard {
            context: document.to_owned(),
            playback: player.report.playback,
            title: player.report.title.clone(),
            artist: player.report.artist.clone(),
            artwork: player.artwork.clone(),
        })
    }

    pub(super) fn toolbar_color(&self) -> Option<u32> {
        self.state.borrow().toolbar_color()
    }

    pub(super) fn article_progress(&self) -> Option<u8> {
        self.state.borrow().article_progress()
    }

    pub(super) fn pdf_card(&self) -> Option<PdfCard> {
        let state = self.state.borrow();
        let (_, document, progress) = state.pdf_viewer()?;
        Some(PdfCard {
            document: document.to_owned(),
            progress,
        })
    }

    pub(super) fn step_pdf(&self, browser: &Browser, document: &str, step: PdfStep) -> Option<()> {
        let state = self.state.borrow();
        let (session, selected, _) = state.pdf_viewer()?;
        if selected != document {
            return None;
        }
        let session = session.map(str::to_owned);
        drop(state);
        let step = match step {
            PdfStep::Previous => -1,
            PdfStep::Next => 1,
        };
        send(
            browser,
            session.as_deref(),
            "Runtime.evaluate",
            json!({
                "uniqueContextId": document,
                "expression": format!("globalThis.watraStepPdfPage({step})"),
                "silent": true
            }),
        )
    }

    pub(super) fn control(
        &self,
        browser: &Browser,
        document: &str,
        player: u32,
        action: MediaAction,
    ) -> Option<()> {
        let state = self.state.borrow();
        let (session, selected, current) = state.selected()?;
        let media = current.report.playback;
        if document != selected || player != media.player {
            return None;
        }
        let session = session.map(str::to_owned);
        drop(state);
        let (action, value) = match action {
            MediaAction::PlayPause => ("play-pause", 0),
            MediaAction::Seek(second) => ("seek", second.min(media.duration?) as i64),
            MediaAction::VolumeStep(delta) => ("volume", i64::from(delta)),
        };
        send(
            browser,
            session.as_deref(),
            "Runtime.evaluate",
            json!({
                "uniqueContextId": document,
                "expression": format!("globalThis.watraControlMedia({player}, '{action}', {value})"),
                "userGesture": action == "play-pause",
                "silent": true
            }),
        )
    }
}

cef::wrap_dev_tools_message_observer! {
    struct MediaObserver {
        state: Rc<RefCell<PlayerState>>,
        dirty: Rc<Cell<bool>>,
        pdf_reading: Rc<PdfReading>,
    }
    impl DevToolsMessageObserver {
        fn on_dev_tools_message(&self, browser: Option<&mut Browser>, message: Option<&[u8]>) -> i32 {
            if let (Some(browser), Some(message)) = (browser, message)
                && message.len() <= 12_288
                && let Ok(event) = serde_json::from_slice::<Value>(message)
            {
                self.handle_event(browser, &event);
            }
            0
        }

        fn on_dev_tools_agent_detached(&self, _browser: Option<&mut Browser>) {
            let mut state = self.state.borrow_mut();
            if state.visible().is_some() || state.pdf_viewer().is_some() || state.article_progress().is_some() || state.toolbar_color().is_some() {
                self.dirty.set(true);
            }
            *state = PlayerState::default();
        }
    }
}

impl MediaObserver {
    fn handle_event(&self, browser: &Browser, event: &Value) -> Option<()> {
        let method = event["method"].as_str()?;
        let session = event["sessionId"].as_str();
        let params = &event["params"];
        let mut state = self.state.borrow_mut();
        match method {
            "Target.attachedToTarget"
                if params["targetInfo"]["type"].as_str() == Some("iframe") =>
            {
                state.target_mut(session)?;
                let child = params["sessionId"].as_str()?;
                if state.frames.contains_key(child) {
                    return None;
                }
                state.frames.insert(
                    child.to_owned(),
                    Target {
                        parent: session.map(str::to_owned),
                        ..Target::default()
                    },
                );
                drop(state);
                install_frame_binding(browser, child);
            }
            "Target.detachedFromTarget" => {
                let before = (
                    state.visible(),
                    state.visible_pdf(),
                    state.article_progress(),
                    state.toolbar_color(),
                );
                state.detach(session, params["sessionId"].as_str()?);
                self.dirty.set(
                    self.dirty.get()
                        || before
                            != (
                                state.visible(),
                                state.visible_pdf(),
                                state.article_progress(),
                                state.toolbar_color(),
                            ),
                );
            }
            "Runtime.executionContextCreated"
            | "Runtime.executionContextDestroyed"
            | "Runtime.executionContextsCleared"
            | "Runtime.bindingCalled" => {
                let before = (
                    state.visible(),
                    state.visible_pdf(),
                    state.article_progress(),
                    state.toolbar_color(),
                );
                state.runtime_event(session, method, params)?;
                self.dirty.set(
                    self.dirty.get()
                        || before
                            != (
                                state.visible(),
                                state.visible_pdf(),
                                state.article_progress(),
                                state.toolbar_color(),
                            ),
                );
                if method == "Runtime.bindingCalled"
                    && let Some(pdf) = params["payload"]
                        .as_str()
                        .and_then(|payload| payload.strip_prefix("pdf:"))
                {
                    drop(state);
                    if pdf == "other" && session.is_none() {
                        self.pdf_reading.not_a_pdf();
                    } else {
                        self.update_pdf_reading(browser);
                    }
                }
            }
            _ => {}
        }
        Some(())
    }

    fn update_pdf_reading(&self, browser: &Browser) -> Option<()> {
        let state = self.state.borrow();
        let (session, document, current) = state.pdf_viewer()?;
        let target = self.pdf_reading.observed(document_url(browser)?, current)?;
        let session = session.map(str::to_owned);
        let document = document.to_owned();
        drop(state);
        send(
            browser,
            session.as_deref(),
            "Runtime.evaluate",
            json!({
                "uniqueContextId": document,
                "expression": format!("globalThis.watraRestorePdfPage({target})"),
                "silent": true
            }),
        )
    }
}

fn install_frame_binding(browser: &Browser, session: &str) {
    for (method, params) in [
        ("Page.enable", json!({})),
        ("Runtime.enable", json!({})),
        (
            "Runtime.addBinding",
            json!({"name": BINDING, "executionContextName": WORLD}),
        ),
        (
            "Page.addScriptToEvaluateOnNewDocument",
            json!({"worldName": WORLD, "runImmediately": true, "source": SCRIPT}),
        ),
    ] {
        send(browser, Some(session), method, params);
    }
    attach_frames(browser, Some(session));
}

fn attach_frames(browser: &Browser, session: Option<&str>) {
    send(
        browser,
        session,
        "Target.setAutoAttach",
        json!({
            "autoAttach": true,
            "waitForDebuggerOnStart": false,
            "flatten": true,
            "filter": [{"type": "iframe"}, {"exclude": true}]
        }),
    );
}

fn send(browser: &Browser, session: Option<&str>, method: &str, params: Value) -> Option<()> {
    // Flattened frame sessions require the raw message API. Reserve a high ID range
    // for these messages so CEF's automatic root command IDs remain independent.
    static NEXT_ID: AtomicU32 = AtomicU32::new(1_000_000_000);
    let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
    let mut message = json!({"id": id, "method": method, "params": params});
    if let Some(session) = session {
        message["sessionId"] = json!(session);
    }
    (browser
        .host()?
        .send_dev_tools_message(Some(message.to_string().as_bytes()))
        != 0)
        .then_some(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn context(state: &mut PlayerState, session: Option<&str>, unique: &str) {
        state.runtime_event(session, "Runtime.executionContextCreated", &json!({
            "context": {"id": 1, "uniqueId": unique, "name": WORLD, "auxData": {"isDefault": false}}
        })).unwrap();
    }

    fn playback(state: &mut PlayerState, session: Option<&str>, playing: bool, elapsed: u64) {
        let payload = json!({
            "player": 1, "playing": playing, "elapsed": elapsed, "duration": 30, "volume": 80
        });
        state
            .runtime_event(
                session,
                "Runtime.bindingCalled",
                &json!({
                    "name": BINDING, "executionContextId": 1, "payload": payload.to_string()
                }),
            )
            .unwrap();
    }

    #[test]
    fn selects_playing_document_without_crossing_target_contexts() {
        let mut state = PlayerState::default();
        state.frames.insert("frame".into(), Target::default());
        context(&mut state, None, "main-document");
        context(&mut state, Some("frame"), "frame-document");
        playback(&mut state, None, true, 0);
        playback(&mut state, Some("frame"), true, 0);
        playback(&mut state, None, true, 1);
        let (session, unique, _) = state.selected().unwrap();
        assert_eq!((session, unique), (Some("frame"), "frame-document"));

        playback(&mut state, Some("frame"), false, 2);
        let (session, unique, player) = state.selected().unwrap();
        assert_eq!(
            (session, unique, player.report.playback.elapsed),
            (None, "main-document", 1)
        );

        state
            .runtime_event(None, "Runtime.executionContextsCleared", &Value::Null)
            .unwrap();
        assert_eq!(state.selected().unwrap().1, "frame-document");
        state.detach(None, "frame");
        assert!(state.selected().is_none());
    }

    #[test]
    fn pdf_progress_requires_a_top_level_pdf_and_a_single_ready_viewer() {
        let mut state = PlayerState::default();
        context(&mut state, None, "main-document");
        for frame in ["viewer", "second-viewer"] {
            state.frames.insert(frame.into(), Target::default());
            context(&mut state, Some(frame), frame);
        }
        let report = |state: &mut PlayerState, session, payload| {
            state
                .runtime_event(
                    session,
                    "Runtime.bindingCalled",
                    &json!({
                        "name": BINDING, "executionContextId": 1, "payload": payload
                    }),
                )
                .unwrap();
        };

        report(&mut state, Some("viewer"), "pdf:1/3");
        report(&mut state, Some("viewer"), "pdf:main");
        assert!(state.pdf_viewer().is_none());
        report(&mut state, None, "pdf:main");
        assert_eq!(
            state.pdf_viewer().map(|(_, _, progress)| progress.page),
            Some(1)
        );
        report(&mut state, Some("viewer"), "pdf:2/3");
        report(&mut state, Some("second-viewer"), "pdf:0/0");
        assert_eq!(
            state.pdf_viewer().map(|(_, _, progress)| progress.page),
            Some(2)
        );
        report(&mut state, Some("second-viewer"), "pdf:1/3");
        assert!(state.pdf_viewer().is_none());
        state.detach(None, "second-viewer");
        assert_eq!(
            state.pdf_viewer().map(|(_, _, progress)| progress.page),
            Some(2)
        );
        state
            .runtime_event(None, "Runtime.executionContextsCleared", &Value::Null)
            .unwrap();
        assert!(state.pdf_viewer().is_none());
    }

    #[test]
    fn toolbar_color_is_document_scoped_and_only_accepts_rgb() {
        let mut state = PlayerState::default();
        context(&mut state, None, "page");
        let report = |state: &mut PlayerState, session, payload| {
            state.runtime_event(
                session,
                "Runtime.bindingCalled",
                &json!({
                    "name": BINDING, "executionContextId": 1, "payload": payload
                }),
            )
        };
        assert!(report(&mut state, Some("frame"), "toolbar:abc123").is_none());
        assert!(report(&mut state, None, "toolbar:ffffff00").is_none());
        assert!(report(&mut state, None, "toolbar:+12345").is_none());
        report(&mut state, None, "toolbar:f0f0f2").unwrap();
        assert_eq!(state.toolbar_color(), Some(0xf0f0f2));
        state
            .runtime_event(None, "Runtime.executionContextsCleared", &Value::Null)
            .unwrap();
        assert!(state.toolbar_color().is_none());
    }

    #[test]
    fn article_progress_is_bounded_and_clears_with_its_document() {
        let mut state = PlayerState::default();
        state.frames.insert("frame".into(), Target::default());
        context(&mut state, None, "article");
        context(&mut state, Some("frame"), "embedded-article");
        let report = |state: &mut PlayerState, session, payload| {
            state.runtime_event(
                session,
                "Runtime.bindingCalled",
                &json!({
                    "name": BINDING, "executionContextId": 1, "payload": payload
                }),
            )
        };
        assert!(report(&mut state, Some("frame"), "reading:30").is_none());
        assert!(state.article_progress().is_none());
        report(&mut state, None, "reading:40").unwrap();
        report(&mut state, None, "reading:150").unwrap();
        assert_eq!(state.article_progress(), Some(40));
        report(&mut state, None, "reading:clear").unwrap();
        assert!(state.article_progress().is_none());
        report(&mut state, None, "reading:77").unwrap();
        state
            .runtime_event(None, "Runtime.executionContextsCleared", &Value::Null)
            .unwrap();
        assert!(state.article_progress().is_none());
    }

    #[test]
    fn ignores_old_context_destruction_and_retires_nested_sessions() {
        let mut state = PlayerState::default();
        state.frames.insert("frame".into(), Target::default());
        state.frames.insert(
            "nested".into(),
            Target {
                parent: Some("frame".into()),
                ..Target::default()
            },
        );
        let nested = Some("nested");
        context(&mut state, nested, "old-document");
        context(&mut state, nested, "new-document");
        playback(&mut state, nested, true, 0);
        state.runtime_event(
            nested,
            "Runtime.executionContextDestroyed",
            &json!({
                "executionContextId": 1, "executionContextUniqueId": "old-document"
            }),
        );
        assert_eq!(state.selected().unwrap().1, "new-document");
        state.detach(None, "nested");
        assert_eq!(state.selected().unwrap().1, "new-document");
        state.detach(None, "frame");
        assert!(state.frames.is_empty());
        assert!(state.selected().is_none());
    }
}
