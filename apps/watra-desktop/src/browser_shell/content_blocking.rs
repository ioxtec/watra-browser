use super::{
    BrowserShell,
    chrome::{self, Icon, Tooltip},
};
use crate::{address_layout::HorizontalBounds, content_blocking::web_host, diagnostics};
use gpui::{prelude::*, *};
use url::Url;

impl BrowserShell {
    fn ad_block_host(&self) -> Option<String> {
        let url = Url::parse(&self.current_page_url()?).ok()?;
        web_host(&url).map(str::to_owned)
    }

    fn toggle_site_ad_blocking(&mut self, space_id: &str, host: &str) {
        if space_id != self.space_id || self.ad_block_host().as_deref() != Some(host) {
            return;
        }

        let mut exceptions = self.ad_block_exceptions.clone();
        if !exceptions.remove(host) {
            exceptions.insert(host.to_owned());
        }
        if let Some(store) = &self.session_store {
            let mut session = self.saved_session();
            session.active_space_mut().ad_block_exceptions = exceptions.clone();
            if let Err(error) = store.write_now(|store| store.save(session)) {
                self.session_save_error = Some("ad-block-save-failed");
                diagnostics::event(&format!("ad_block.save_failed={error}"));
                return;
            }
        }

        if self.session_save_error == Some("ad-block-save-failed") {
            self.session_save_error = None;
        }
        self.renderer.set_ad_block_exceptions(space_id, &exceptions);
        self.ad_block_exceptions = exceptions;
        self.reload_page();
    }
}

pub(super) fn address_control(
    shell: &BrowserShell,
    bounds: HorizontalBounds,
    cx: &mut Context<BrowserShell>,
) -> Option<Stateful<Div>> {
    if shell.address_editing.get() || bounds.width < 54. {
        return None;
    }
    let host = shell.ad_block_host()?;
    let space_id = shell.space_id.clone();
    let allowed = shell.ad_block_exceptions.contains(&host);
    let label = shell.localization.text(if allowed {
        "ad-block-enable-site"
    } else {
        "ad-block-disable-site"
    });
    let palette = shell.chrome();
    let color = if allowed {
        palette.dim
    } else {
        shell.chrome_accent()
    };
    Some(
        div()
            .id("ad-block-site")
            .flex()
            .flex_shrink_0()
            .items_center()
            .justify_center()
            .size(px(24.))
            .rounded(px(6.))
            .hover(|style| style.bg(rgba(palette.hover)))
            .tooltip(move |_, cx| cx.new(|_| Tooltip(label.clone(), palette)).into())
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |shell, _, _, cx| {
                    cx.stop_propagation();
                    shell.toggle_site_ad_blocking(&space_id, &host);
                    cx.notify();
                }),
            )
            .child(chrome::icon(Icon::AdBlock { allowed }, rgb(color))),
    )
}
