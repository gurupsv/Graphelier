//! The app's icon, in the appearance the app is drawn in: window icon, macOS Dock tile and top bar logo.
//! The images come from `assets/icon/make.py`.

use egui::{Context, Id, TextureHandle, TextureOptions, ViewportCommand};

const DOCK_DARK: &[u8] = include_bytes!("../assets/icon/dock-dark.png");
const DOCK_LIGHT: &[u8] = include_bytes!("../assets/icon/dock-light.png");
const LOGO_DARK: &[u8] = include_bytes!("../assets/icon/logo-dark.png");
const LOGO_LIGHT: &[u8] = include_bytes!("../assets/icon/logo-light.png");

/// The window icon of one appearance. `None` only if the built-in image cannot be decoded (a test rules that out).
pub fn window_icon(dark: bool) -> Option<egui::IconData> {
    eframe::icon_data::from_png_bytes(if dark { DOCK_DARK } else { DOCK_LIGHT }).ok()
}

/// Call every frame: changes the window and Dock icon when the appearance changed.
pub fn sync(ctx: &Context, dark: bool) {
    let id = Id::unique("appicon_shown");
    if ctx.data(|d| d.get_temp::<bool>(id)) == Some(dark) {
        return;
    }
    ctx.data_mut(|d| d.insert_temp(id, dark));
    // Windows and X11. macOS has no window icons and ignores this; Wayland takes the icon from the desktop entry.
    if let Some(icon) = window_icon(dark) {
        ctx.send_viewport_cmd(ViewportCommand::Icon(Some(std::sync::Arc::new(icon))));
    }
    #[cfg(target_os = "macos")]
    set_dock_tile(if dark { DOCK_DARK } else { DOCK_LIGHT });
}

/// Draws the icon as the Dock tile's content. `setApplicationIconImage` would also reach the app switcher, but it is
/// `unsafe`, and this is not. Does nothing off the main thread (tests).
#[cfg(target_os = "macos")]
fn set_dock_tile(png: &[u8]) {
    use objc2_app_kit::{NSApplication, NSImage, NSImageView};
    use objc2_foundation::{MainThreadMarker, NSData};

    let Some(mtm) = MainThreadMarker::new() else { return };
    let Some(image) = NSImage::initWithData(mtm.alloc(), &NSData::with_bytes(png)) else { return };
    let tile = NSApplication::sharedApplication(mtm).dockTile();
    tile.setContentView(Some(&NSImageView::imageViewWithImage(&image, mtm)));
    tile.display();
}

/// The top bar logo, uploaded once per appearance.
pub fn logo(ctx: &Context, dark: bool) -> Option<TextureHandle> {
    let id = Id::unique(("appicon_logo", dark));
    if let Some(texture) = ctx.data(|d| d.get_temp::<TextureHandle>(id)) {
        return Some(texture);
    }
    let icon = eframe::icon_data::from_png_bytes(if dark { LOGO_DARK } else { LOGO_LIGHT }).ok()?;
    let image = egui::ColorImage::from_rgba_unmultiplied([icon.width as usize, icon.height as usize], &icon.rgba);
    // Mipmaps: the image is several times the size it is drawn at.
    let options = TextureOptions { mipmap_mode: Some(egui::TextureFilter::Linear), ..TextureOptions::LINEAR };
    let texture = ctx.load_texture(if dark { "logo-dark" } else { "logo-light" }, image, options);
    ctx.data_mut(|d| d.insert_temp(id, texture.clone()));
    Some(texture)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_built_in_image_decodes_and_the_appearances_differ() {
        let ctx = Context::default();
        for dark in [false, true] {
            assert_eq!(window_icon(dark).map(|i| i.width), Some(512));
            assert!(logo(&ctx, dark).is_some());
        }
        assert_ne!(window_icon(true).map(|i| i.rgba), window_icon(false).map(|i| i.rgba));
    }

    #[test]
    fn the_window_icon_is_sent_only_when_the_appearance_changes() {
        let ctx = Context::default();
        let sent = |dark| {
            let mut out = ctx.run_ui(Default::default(), |ui| sync(ui.ctx(), dark));
            out.textures_delta.clear(); // nothing paints here
            out.viewport_output.into_values().flat_map(|v| v.commands).filter(|c| matches!(c, ViewportCommand::Icon(_))).count()
        };
        assert_eq!([sent(false), sent(false), sent(true), sent(true), sent(false)], [1, 0, 1, 0, 1]);
    }
}
