//! Branch ikon seti: Phosphor Icons (regular, MIT — data/icons/branch/LICENSE-phosphor),
//! `branch-*-symbolic` adıyla gömülü; GTK metin rengiyle boyar ve masaüstünün
//! kendi ikon adlarını gölgelemez. Shift'teki düzenin aynısı.

macro_rules! icons {
    ($($c:ident = $n:literal),* $(,)?) => {
        $(pub const $c: &str = concat!("branch-", $n, "-symbolic");)*
    };
}

icons! {
    CHANGES = "git-diff",
    LANES = "kanban",
    HISTORY = "clock-counter-clockwise",
    BRANCH = "git-branch",
    PULL_REQUEST = "git-pull-request",
    ISSUE = "record",
    UNDO = "arrow-counter-clockwise",
    FETCH = "arrows-clockwise",
    PULL = "cloud-arrow-down",
    PUSH = "cloud-arrow-up",
    GITHUB = "github-logo",
    SETTINGS = "gear-six",
    ADD = "plus",
    CLOSE = "x",
    DELETE = "trash",
    EDIT = "pencil-simple",
    COPY = "copy",
    STASH = "archive",
    TAG = "tag",
    MERGE = "git-merge",
    COMMIT = "git-commit",
    FOLDER = "folder",
    FOLDER_NEW = "folder-plus",
    CLONE = "download-simple",
    CHECK = "check",
    EXTERNAL = "arrow-square-out",
    WARNING = "warning",
    REMOVE = "minus",
    REPO = "book-bookmark",
    COMMENT = "chat-circle",
    CARET = "caret-down",
    SIGN_OUT = "sign-out",
    PUBLISH = "globe-simple",
    GRIP = "dots-six-vertical",
    CARET_RIGHT = "caret-right",
    TREE = "tree-structure",
    FLAT = "list-dashes",
    SIDEBAR = "sidebar-simple",
    MENU = "list",
    INFO = "info",
    FILE_HISTORY = "file-magnifying-glass",
    CHERRY = "git-fork",
    STOP = "stop-circle",
    PUSH_TAG = "arrow-fat-lines-up",
    COMPUTER = "desktop",
    SLIDERS = "sliders-horizontal",
    HELP = "question",
}

/// Gömülü ikonları ve uygulama simgesini ikon temasına kaydeder.
pub fn register() {
    let bytes = glib::Bytes::from_static(include_bytes!(concat!(
        env!("OUT_DIR"),
        "/resources.gresource"
    )));
    if let Ok(res) = gtk4::gio::Resource::from_data(&bytes) {
        gtk4::gio::resources_register(&res);
        if let Some(display) = gtk4::gdk::Display::default() {
            gtk4::IconTheme::for_display(&display)
                .add_resource_path("/com/ensignsoft/Branch/icons");
        }
    }
}

/// İkon + etiket içeren düğme içeriği.
pub fn label_box(icon: &str, label: &str) -> gtk4::Box {
    use gtk4::prelude::*;
    let b = gtk4::Box::new(gtk4::Orientation::Horizontal, 6);
    b.append(&gtk4::Image::from_icon_name(icon));
    b.append(&gtk4::Label::new(Some(label)));
    b
}

/// İkon + etiketli düğme.
pub fn button(icon: &str, label: &str) -> gtk4::Button {
    let b = gtk4::Button::new();
    use gtk4::prelude::*;
    b.set_child(Some(&label_box(icon, label)));
    b
}

/// Yalnız ikonlu düz düğme.
pub fn icon_button(icon: &str, tooltip: &str) -> gtk4::Button {
    use gtk4::prelude::*;
    let b = gtk4::Button::from_icon_name(icon);
    b.add_css_class("flat");
    b.set_tooltip_text(Some(tooltip));
    b.set_valign(gtk4::Align::Center);
    b
}
