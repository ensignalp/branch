//! Branch tasarım sistemi — Shift'in (shift-rust) tasarımının birebir aynısı.
//!
//! Palet (quick-send `QsPalette`), köşeler, gölgeler, geçişler ve animasyonlar
//! Shift'in `theme.rs` dosyasından alınmıştır: kurallar `shift_rules.css`
//! olarak kaynağıyla aynı tutulur (yalnız adlar shift → branch), Branch'e
//! özgü bileşenler `branch_rules.css`'te Shift deyimleriyle yazılır.
//! Pencere köşesi (varsayılan 18 px), kart köşesi (15 px), vurgu kutucukları
//! ve yoğunluk Shift'teki gibi Tercihler'den ayarlanır.

use gtk4::prelude::*;
use std::cell::{Cell, RefCell};
use std::rc::Rc;

pub type Rgb = (f64, f64, f64);

struct Palette {
    bg: &'static str,
    sidebar: &'static str,
    card: &'static str,
    card_hover: &'static str,
    input: &'static str,
    border: &'static str,
    text: &'static str,
    sub: &'static str,
    faint: &'static str,
    chip: &'static str,
    danger: &'static str,
    success: &'static str,
    warning: &'static str,
    accent: &'static str,
}

// quick-send QsPalette.darkPalette / .light — Shift ile aynı.
const DARK: Palette = Palette {
    bg: "#111214",
    sidebar: "#17181b",
    card: "#1b1c20",
    card_hover: "#222328",
    input: "#141518",
    border: "#2a2b30",
    text: "#f2f2f2",
    sub: "#a3a3a3",
    faint: "#26272c",
    chip: "#222327",
    danger: "#ff6b6b",
    success: "#3ccf8e",
    warning: "#f5a524",
    accent: "#3b82f6",
};

const LIGHT: Palette = Palette {
    bg: "#f2f3f7",
    sidebar: "#e9ebf0",
    card: "#ffffff",
    card_hover: "#f7f8fb",
    input: "#ffffff",
    border: "#e1e3ea",
    text: "#17181c",
    sub: "#6e7079",
    faint: "#e3e4ea",
    chip: "#ecedf2",
    danger: "#e5484d",
    success: "#1a9f5b",
    warning: "#c77c02",
    accent: "#3478f6",
};

fn rgb_css((r, g, b): Rgb) -> String {
    format!(
        "rgb({},{},{})",
        (r * 255.0).round(),
        (g * 255.0).round(),
        (b * 255.0).round()
    )
}

/// Tercihler'deki vurgu kutucukları: (kimlik, renk, ad) — Shift ile aynı.
pub const ACCENTS: [(&str, &str, &str); 7] = [
    ("blue", "#3b82f6", "Mavi"),
    ("teal", "#0fa5a0", "Turkuaz"),
    ("green", "#22a35a", "Yeşil"),
    ("orange", "#ea7a1a", "Turuncu"),
    ("red", "#e5484d", "Kırmızı"),
    ("pink", "#d6409f", "Pembe"),
    ("violet", "#8b5cf6", "Mor"),
];

/// Pencere köşesi seçenekleri (Shift: Yok/12/15/18/20).
pub const RADII: [(u32, &str); 5] = [(0, "Yok"), (12, "12"), (15, "15"), (18, "18"), (20, "20")];
/// Kart köşesi seçenekleri (Shift: 6/10/12/15/18).
pub const CARD_RADII: [(u32, &str); 5] = [(6, "6"), (10, "10"), (12, "12"), (15, "15"), (18, "18")];

const SHIFT_RULES: &str = include_str!("shift_rules.css");
const SHIFT_COMPACT: &str = include_str!("shift_compact.css");
const BRANCH_RULES: &str = include_str!("branch_rules.css");

/// Tercihlerden gelen görünüm ayarları.
#[derive(Clone, Debug, PartialEq)]
pub struct Look {
    pub mode: String,
    /// "system" | ACCENTS kimliği | "#rrggbb"
    pub accent: String,
    pub compact: bool,
    pub font_scale: f64,
    pub diff_font: String,
    pub window_radius: u32,
    pub card_radius: u32,
}

impl Look {
    pub fn from_prefs(mode: &str, p: &branch_core::UiPrefs) -> Self {
        Look {
            mode: mode.to_string(),
            accent: p.accent.clone(),
            compact: p.density == "compact",
            font_scale: p.font_scale.clamp(0.8, 1.4),
            diff_font: p.diff_font.clone(),
            window_radius: p.window_radius,
            card_radius: p.card_radius,
        }
    }
}

fn safe_font(f: &str) -> String {
    // CSS'e yalnız güvenli karakterler (enjeksiyon/çözümleme hatası önlemi).
    let clean: String = f
        .chars()
        .filter(|c| c.is_alphanumeric() || " -_".contains(*c))
        .collect();
    if clean.trim().is_empty() {
        "monospace".into()
    } else {
        clean
    }
}

fn css(dark: bool, portal_accent: Option<Rgb>, look: &Look) -> String {
    let p = if dark { &DARK } else { &LIGHT };
    let preset = ACCENTS
        .iter()
        .find(|a| a.0 == look.accent)
        .map(|a| a.1.to_string())
        // Eski "logo" tercihi mavi kutucuğa denk gelir.
        .or_else(|| (look.accent == "logo").then(|| ACCENTS[0].1.to_string()))
        .or_else(|| {
            let c = look.accent.as_str();
            (c.starts_with('#') && c.len() == 7 && c[1..].chars().all(|x| x.is_ascii_hexdigit()))
                .then(|| c.to_string())
        });
    let accent = preset.unwrap_or_else(|| {
        portal_accent
            .map(rgb_css)
            .unwrap_or_else(|| p.accent.to_string())
    });
    let defs = format!(
        "@define-color b_bg {};\n@define-color b_sidebar {};\n@define-color b_card {};\n\
@define-color b_card_hover {};\n@define-color b_input {};\n@define-color b_border {};\n\
@define-color b_text {};\n@define-color b_sub {};\n@define-color b_faint {};\n\
@define-color b_chip {};\n@define-color b_danger {};\n@define-color b_success {};\n\
@define-color b_warning {};\n@define-color b_accent {accent};\n@define-color b_orange #f08a1c;\n\
@define-color accent_color {accent};\n@define-color accent_bg_color {accent};\n\
@define-color theme_selected_bg_color {accent};\n",
        p.bg,
        p.sidebar,
        p.card,
        p.card_hover,
        p.input,
        p.border,
        p.text,
        p.sub,
        p.faint,
        p.chip,
        p.danger,
        p.success,
        p.warning
    );
    let mut swatches = String::new();
    for (id, colour, _) in ACCENTS {
        swatches.push_str(&format!(
            "button.swatch.swatch-{id}, button.swatch.swatch-{id}:hover, button.swatch.swatch-{id}:checked {{ background-color: {colour}; }}\n.swatch-line.swatch-line-{id} {{ background-color: {colour}; }}\n"
        ));
    }
    let r = look.window_radius;
    // Pencere köşeleri (yalnız istemci tarafı dekorasyonda) ve içerik kırpması — Shift ile aynı.
    let radius = format!(
        "window.branch.csd, .branch-dialog.csd {{ border-radius: {r}px; }}\n\
window.branch.csd > .titlebar, window.branch.csd > headerbar, .branch-dialog.csd > headerbar {{ border-top-left-radius: {r}px; border-top-right-radius: {r}px; }}\n\
window.branch.csd .window-content {{ border-bottom-left-radius: {r}px; border-bottom-right-radius: {r}px; }}\n\
window.branch.csd.maximized, window.branch.csd.fullscreen, window.branch.csd.tiled, window.branch.csd.tiled-top, window.branch.csd.tiled-left, window.branch.csd.tiled-right, window.branch.csd.tiled-bottom {{ border-radius: 0; }}\n\
window.branch.csd.maximized > headerbar, window.branch.csd.tiled > headerbar, window.branch.csd.tiled-top > headerbar, window.branch.csd.tiled-left > headerbar, window.branch.csd.tiled-right > headerbar, window.branch.csd.fullscreen > headerbar {{ border-radius: 0; }}\n\
window.branch.csd.maximized .window-content, window.branch.csd.tiled .window-content, window.branch.csd.tiled-top .window-content, window.branch.csd.tiled-left .window-content, window.branch.csd.tiled-right .window-content, window.branch.csd.tiled-bottom .window-content, window.branch.csd.fullscreen .window-content {{ border-radius: 0; }}\n"
    );
    // Yüzen kartların kendi köşesi (Tercihler → Kart köşesi).
    let inner = look.card_radius;
    let radius = radius
        + &format!(
            ".sidebar, .bottom-panel, .files-header, .pane, .lane-column, listview.rich-list, list.boxed-list {{ border-radius: {inner}px; }}\n\
paned.split > separator {{ min-width: 3px; min-height: 3px; }}\n"
        );
    let density = if look.compact { SHIFT_COMPACT } else { "" };
    let extra = format!(
        "window.branch, .branch-dialog, window.branch popover {{ font-size: {:.0}%; }}\n\
textview.diff-text, textview.diff-text text, .diff-file-title, .file-path {{ font-family: \"{}\", monospace; }}\n",
        look.font_scale * 100.0,
        safe_font(&look.diff_font)
    );
    defs + SHIFT_RULES + BRANCH_RULES + &swatches + &radius + density + &extra
}

/// Masaüstünün koyu tercihini okur ve stil sayfasını yeniden kurar.
pub struct Theme {
    provider: gtk4::CssProvider,
    settings: gtk4::Settings,
    look: RefCell<Look>,
    accent: Cell<Option<Rgb>>,
    system_theme: RefCell<String>,
    system_prefer_dark: bool,
}

thread_local! {
    static THEME: RefCell<Option<Rc<Theme>>> = const { RefCell::new(None) };
}

fn enum_nick(obj: &impl IsA<glib::Object>, prop: &str) -> Option<String> {
    obj.find_property(prop)?;
    let value = obj.property_value(prop);
    glib::EnumValue::from_value(&value).map(|(_, v)| v.nick().to_string())
}

/// Temayı kurar.
pub fn install(display: &gtk4::gdk::Display, look: Look) {
    let settings = gtk4::Settings::for_display(display);
    let system_theme = settings
        .gtk_theme_name()
        .map(|s| s.to_string())
        .unwrap_or_default();
    let theme = Rc::new(Theme {
        provider: gtk4::CssProvider::new(),
        settings: settings.clone(),
        look: RefCell::new(look),
        accent: Cell::new(None),
        system_theme: RefCell::new(system_theme),
        system_prefer_dark: settings.is_gtk_application_prefer_dark_theme(),
    });
    gtk4::style_context_add_provider_for_display(
        display,
        &theme.provider,
        gtk4::STYLE_PROVIDER_PRIORITY_APPLICATION,
    );
    let t = Rc::clone(&theme);
    settings.connect_notify_local(Some("gtk-interface-color-scheme"), move |_, _| t.reload());
    let t = Rc::clone(&theme);
    settings.connect_gtk_theme_name_notify(move |s| {
        let name = s
            .gtk_theme_name()
            .map(|n| n.to_string())
            .unwrap_or_default();
        if name != "Adwaita" {
            *t.system_theme.borrow_mut() = name;
            t.reload();
        }
    });
    let t = Rc::clone(&theme);
    crate::ui::accent::watch(move |rgb| {
        t.accent.set(rgb);
        t.reload();
    });
    theme.reload();
    THEME.with(|cell| *cell.borrow_mut() = Some(theme));
}

/// Görünüm tercihlerini uygular (Tercihler penceresi, anında).
pub fn apply(look: Look) {
    THEME.with(|cell| {
        if let Some(t) = cell.borrow().as_ref() {
            *t.look.borrow_mut() = look;
            t.reload();
        }
    });
}

/// Koyu kip etkin mi (graf/diff çizimleri için).
pub fn is_dark() -> bool {
    THEME.with(|cell| cell.borrow().as_ref().map(|t| t.is_dark()).unwrap_or(false))
}

impl Theme {
    fn system_dark(&self) -> bool {
        match enum_nick(&self.settings, "gtk-interface-color-scheme").as_deref() {
            Some("dark") => true,
            Some("light") => false,
            _ => {
                self.system_prefer_dark
                    || self.system_theme.borrow().to_lowercase().contains("dark")
                    || gnome_prefers_dark()
            }
        }
    }

    fn is_dark(&self) -> bool {
        match self.look.borrow().mode.as_str() {
            "dark" => true,
            "light" => false,
            _ => self.system_dark(),
        }
    }

    fn reload(&self) {
        let dark = self.is_dark();
        if self.settings.gtk_theme_name().as_deref() != Some("Adwaita") {
            self.settings.set_gtk_theme_name(Some("Adwaita"));
        }
        self.settings.set_gtk_application_prefer_dark_theme(dark);
        let look = self.look.borrow().clone();
        self.provider
            .load_from_string(&css(dark, self.accent.get(), &look));
    }
}

fn gnome_prefers_dark() -> bool {
    let schema = "org.gnome.desktop.interface";
    let Some(src) = gtk4::gio::SettingsSchemaSource::default() else {
        return false;
    };
    let Some(s) = src.lookup(schema, true) else {
        return false;
    };
    s.has_key("color-scheme")
        && gtk4::gio::Settings::new(schema).string("color-scheme") == "prefer-dark"
}
