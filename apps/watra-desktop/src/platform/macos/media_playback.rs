use crate::media_playback::{MediaAction, MediaCard, MediaPlayback};
use cef::rc::Rc as _;
use cef::{
    Browser, CefString, DevToolsMessageObserver, DictionaryValue, ImplBrowser, ImplBrowserHost,
    ImplDevToolsMessageObserver, ImplDictionaryValue, Registration, WrapDevToolsMessageObserver,
};
use serde_json::Value;
use std::{
    cell::{Cell, RefCell},
    collections::HashMap,
    rc::Rc,
};

const WORLD: &str = "watra-media-playback";
const BINDING: &str = "watraMediaPlayback";

#[derive(Default)]
struct PlayerState {
    contexts: HashMap<i64, String>,
    player: Option<(i64, MediaPlayback)>,
}

pub(super) struct MediaMonitor {
    state: Rc<RefCell<PlayerState>>,
    _registration: Registration,
}

impl MediaMonitor {
    pub(super) fn start(browser: &Browser, dirty: Rc<Cell<bool>>) -> Option<Self> {
        let state = Rc::new(RefCell::new(PlayerState::default()));
        let mut observer = MediaObserver::new(state.clone(), dirty);
        let registration = watra_engine_cef::install_isolated_document_binding(
            browser,
            &mut observer,
            WORLD,
            BINDING,
            include_str!("media_playback.js"),
        )?;
        Some(Self {
            state,
            _registration: registration,
        })
    }

    pub(super) fn snapshot(&self) -> Option<MediaCard> {
        let state = self.state.borrow();
        let (id, playback) = state.player?;
        Some(MediaCard {
            context: state.contexts.get(&id)?.clone(),
            playback,
        })
    }

    pub(super) fn control(
        &self,
        browser: &Browser,
        document: &str,
        player: u32,
        action: MediaAction,
    ) -> Option<()> {
        let state = self.state.borrow();
        let (context, media) = state.player?;
        if player != media.player {
            return None;
        }
        if state.contexts.get(&context)?.as_str() != document {
            return None;
        }
        drop(state);
        let (action, value) = match action {
            MediaAction::PlayPause => ("play-pause", 0),
            MediaAction::Seek(second) => ("seek", second.min(media.duration?) as i64),
            MediaAction::VolumeStep(delta) => ("volume", i64::from(delta)),
        };
        let mut params = cef::dictionary_value_create()?;
        set_string(&mut params, "uniqueContextId", document);
        set_string(
            &mut params,
            "expression",
            &format!("globalThis.watraControlMedia({player}, '{action}', {value})"),
        );
        params.set_bool(
            Some(&CefString::from("userGesture")),
            i32::from(action == "play-pause"),
        );
        params.set_bool(Some(&CefString::from("silent")), 1);
        let id = browser.host()?.execute_dev_tools_method(
            0,
            Some(&CefString::from("Runtime.evaluate")),
            Some(&mut params),
        );
        (id != 0).then_some(())
    }
}

cef::wrap_dev_tools_message_observer! {
    struct MediaObserver {
        state: Rc<RefCell<PlayerState>>,
        dirty: Rc<Cell<bool>>,
    }
    impl DevToolsMessageObserver {
        fn on_dev_tools_event(
            &self,
            _browser: Option<&mut Browser>,
            method: Option<&CefString>,
            params: Option<&[u8]>,
        ) {
            let Some(method) = method.map(ToString::to_string) else {
                return;
            };
            if method == "Runtime.executionContextsCleared" {
                self.reset();
                return;
            }
            if !matches!(
                method.as_str(),
                "Runtime.executionContextCreated" | "Runtime.executionContextDestroyed" | "Runtime.bindingCalled"
            ) {
                return;
            }
            let Some(value) = params.filter(|params| params.len() <= 8192)
                .and_then(|params| serde_json::from_slice::<Value>(params).ok()) else {
                return;
            };
            self.handle_event(&method, &value);
        }

        fn on_dev_tools_agent_detached(&self, _browser: Option<&mut Browser>) {
            self.reset();
        }
    }
}

impl MediaObserver {
    fn handle_event(&self, method: &str, value: &Value) -> Option<()> {
        let mut state = self.state.borrow_mut();
        match method {
            "Runtime.executionContextCreated" => {
                let context = &value["context"];
                if context["name"].as_str()? == WORLD
                    && context["auxData"]["isDefault"].as_bool() == Some(false)
                {
                    state.contexts.insert(
                        context["id"].as_i64()?,
                        context["uniqueId"].as_str()?.to_owned(),
                    );
                }
            }
            "Runtime.executionContextDestroyed" => {
                let id = value["executionContextId"].as_i64()?;
                state.contexts.remove(&id);
                if state.player.is_some_and(|(context, _)| context == id) {
                    self.update(&mut state, None);
                }
            }
            "Runtime.bindingCalled" => {
                let id = value["executionContextId"].as_i64()?;
                if value["name"].as_str()? != BINDING || !state.contexts.contains_key(&id) {
                    return None;
                }
                let media: Option<MediaPlayback> =
                    serde_json::from_str(value["payload"].as_str()?).ok()?;
                if let Some(media) = media.filter(|media| media.volume <= 100) {
                    self.update(&mut state, Some((id, media)));
                } else if media.is_none() && state.player.is_some_and(|(context, _)| context == id)
                {
                    self.update(&mut state, None);
                }
            }
            _ => {}
        }
        Some(())
    }

    fn reset(&self) {
        let mut state = self.state.borrow_mut();
        state.contexts.clear();
        self.update(&mut state, None);
    }

    fn update(&self, state: &mut PlayerState, player: Option<(i64, MediaPlayback)>) {
        if state.player != player {
            state.player = player;
            self.dirty.set(true);
        }
    }
}

fn set_string(params: &mut DictionaryValue, key: &str, value: &str) {
    params.set_string(Some(&CefString::from(key)), Some(&CefString::from(value)));
}
