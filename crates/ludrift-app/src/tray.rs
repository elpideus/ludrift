//! Ludrift's tray icon (the desktop's StatusNotifierItem): there whenever Ludrift runs, its window
//! open or closed. A click brings the window (opening it when it's closed); its menu has Open
//! Ludrift and Quit Ludrift. Closing the window leaves Ludrift here.

use crate::i18n::t;
use std::sync::mpsc::Sender;
use std::time::Duration;

/// What the tray asks of the program.
pub enum TrayAsk {
    /// The window, brought forward with the desktop's activation token when it gave one.
    Show(Option<String>),
    Quit,
}

struct LudriftTray {
    ask: Sender<TrayAsk>,
}

/// The desktop's token for the click being handled (it may arrive a moment after the click).
fn token() -> Option<String> {
    for _ in 0..20 {
        if let Some(t) = ksni::current_xdg_activation_token() {
            return Some(t);
        }
        std::thread::sleep(Duration::from_millis(1));
    }
    None
}

impl ksni::Tray for LudriftTray {
    fn id(&self) -> String {
        "ludrift".into()
    }

    fn title(&self) -> String {
        "Ludrift".into()
    }

    fn category(&self) -> ksni::Category {
        ksni::Category::ApplicationStatus
    }

    fn icon_name(&self) -> String {
        "ludrift".into()
    }

    fn icon_pixmap(&self) -> Vec<ksni::Icon> {
        icons().to_vec()
    }

    fn tool_tip(&self) -> ksni::ToolTip {
        ksni::ToolTip {
            title: "Ludrift".into(),
            ..Default::default()
        }
    }

    fn activate(&mut self, _x: i32, _y: i32) {
        let _ = self.ask.send(TrayAsk::Show(token()));
    }

    fn menu(&self) -> Vec<ksni::MenuItem<Self>> {
        use ksni::menu::StandardItem;
        vec![
            StandardItem {
                label: t("tray-open").into(),
                activate: Box::new(|t: &mut Self| {
                    let _ = t.ask.send(TrayAsk::Show(token()));
                }),
                ..Default::default()
            }
            .into(),
            ksni::MenuItem::Separator,
            StandardItem {
                label: t("tray-quit").into(),
                icon_name: "application-exit".into(),
                activate: Box::new(|t: &mut Self| {
                    let _ = t.ask.send(TrayAsk::Quit);
                }),
                ..Default::default()
            }
            .into(),
        ]
    }
}

/// Asks the tray to show its menu again (its words, after a language change).
static REFRESH: std::sync::Mutex<Option<Box<dyn Fn() + Send>>> = std::sync::Mutex::new(None);

/// The tray's menu, put in words again.
pub fn refresh() {
    if let Some(f) = REFRESH.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
        f();
    }
}

/// The tray icon, as long as the returned handle lives; `None` when the desktop has no tray (then
/// closing the window quits Ludrift, as it can't be reached otherwise).
pub fn start(ask: Sender<TrayAsk>) -> Option<ksni::blocking::Handle<impl ksni::Tray>> {
    use ksni::blocking::TrayMethods as _;
    match (LudriftTray { ask }).spawn() {
        Ok(handle) => {
            let again = handle.clone();
            *REFRESH.lock().unwrap_or_else(|e| e.into_inner()) = Some(Box::new(move || {
                again.update(|_| {});
            }));
            Some(handle)
        }
        Err(e) => {
            log::warn!("no tray icon: {e}");
            None
        }
    }
}

/// Ludrift's icon, from the brand kit, in the sizes trays use (ARGB, as the protocol wants).
fn icons() -> &'static [ksni::Icon] {
    static ICONS: std::sync::OnceLock<Vec<ksni::Icon>> = std::sync::OnceLock::new();
    ICONS.get_or_init(|| {
        const PNGS: [&[u8]; 4] = [
            include_bytes!("../../../branding/kit/icons/hicolor/22x22/apps/ludrift.png"),
            include_bytes!("../../../branding/kit/icons/hicolor/32x32/apps/ludrift.png"),
            include_bytes!("../../../branding/kit/icons/hicolor/48x48/apps/ludrift.png"),
            include_bytes!("../../../branding/kit/icons/hicolor/64x64/apps/ludrift.png"),
        ];
        PNGS.iter().filter_map(|png| argb(png)).collect()
    })
}

fn argb(png: &[u8]) -> Option<ksni::Icon> {
    let img = image::load_from_memory_with_format(png, image::ImageFormat::Png)
        .ok()?
        .into_rgba8();
    let (width, height) = img.dimensions();
    let data = img
        .pixels()
        .flat_map(|p| {
            let [r, g, b, a] = p.0;
            [a, r, g, b]
        })
        .collect();
    Some(ksni::Icon {
        width: width as i32,
        height: height as i32,
        data,
    })
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_icon_comes_in_its_sizes() {
        let icons = super::icons();
        assert_eq!(
            icons.iter().map(|i| i.width).collect::<Vec<_>>(),
            [22, 32, 48, 64]
        );
        assert!(
            icons
                .iter()
                .all(|i| i.data.len() == (i.width * i.height * 4) as usize)
        );
    }
}
