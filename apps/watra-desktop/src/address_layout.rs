/// Geometry shared by the GPUI address display and the native editor.
pub(crate) const BAR_TOP: f32 = 13.;
pub(crate) const BAR_HEIGHT: f32 = 30.;

#[derive(Clone, Copy)]
pub(crate) struct AddressBarBounds {
    pub(crate) left: f32,
    pub(crate) width: f32,
}

impl AddressBarBounds {
    pub(crate) fn right(self) -> f32 {
        self.left + self.width
    }

    pub(crate) fn text_left(self, secure: bool) -> f32 {
        // Eight points of padding, then 16-point icons with eight-point gaps.
        self.left + if secure { 56. } else { 32. }
    }
}

pub(crate) fn address_bar(viewport_width: f32, effective_sidebar_width: f32) -> AddressBarBounds {
    let cef_left = effective_sidebar_width + 9.;
    let cef_width = (viewport_width - cef_left - 16.).max(0.);
    let width = cef_width * 0.7;
    AddressBarBounds {
        left: cef_left + (cef_width - width) / 2.,
        width,
    }
}

#[derive(Clone, Copy)]
pub(crate) struct AddressEditorBounds {
    pub(crate) left: f32,
    pub(crate) top: f32,
    pub(crate) width: f32,
    pub(crate) height: f32,
}

impl AddressEditorBounds {
    pub(crate) fn right(self) -> f32 {
        self.left + self.width
    }
}

pub(crate) fn address_editor(bar: AddressBarBounds) -> AddressEditorBounds {
    // A narrow margin makes the idle bar appear to expand into the editor.
    AddressEditorBounds {
        left: bar.left - 12.,
        top: BAR_TOP - 3.,
        width: bar.width + 24.,
        height: 190.,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn editor_expands_around_centered_address_bar() {
        let bar = address_bar(1200., 240.);
        let editor = address_editor(bar);

        assert_eq!(bar.left, 389.25);
        assert_eq!(bar.width, 654.5);
        assert_eq!(editor.left, 377.25);
        assert_eq!(editor.right(), bar.right() + 12.);
        assert_eq!(editor.top, BAR_TOP - 3.);
    }

    #[test]
    fn text_origin_accounts_for_security_icon() {
        let bar = address_bar(1200., 240.);
        assert_eq!(bar.text_left(false), 421.25);
        assert_eq!(bar.text_left(true), 445.25);
    }
}
