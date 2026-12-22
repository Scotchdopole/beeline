//! Windows Settings pages Beeline can open directly. Windows has no supported
//! way to list them, so this is a curated list of documented `ms-settings:`
//! URIs with their Windows 11 names and extra search words.

pub struct SettingsPage {
    /// Name as Windows 11 shows it.
    pub name: &'static str,
    /// Documented `ms-settings:` URI.
    pub uri: &'static str,
    /// The page's pictogram in the Segoe Fluent Icons font, as Windows Settings shows it.
    pub glyph: char,
    pub keywords: &'static [&'static str],
}

const fn page(name: &'static str, uri: &'static str, glyph: char, keywords: &'static [&'static str]) -> SettingsPage {
    SettingsPage { name, uri, glyph, keywords }
}

pub const SETTINGS_PAGES: &[SettingsPage] = &[
    // System
    page("Display", "ms-settings:display", '\u{E7F4}', &["screen", "monitor", "resolution", "brightness", "scale", "hdr"]),
    page("Night light", "ms-settings:nightlight", '\u{E708}', &["blue light", "warm", "eye"]),
    page("Graphics", "ms-settings:display-advancedgraphics", '\u{F211}', &["gpu", "graphics card"]),
    page("Sound", "ms-settings:sound", '\u{E767}', &["audio", "volume", "speakers", "headphones", "microphone", "output", "input"]),
    page("Volume mixer", "ms-settings:apps-volume", '\u{E9E9}', &["app volume", "audio"]),
    page("Notifications", "ms-settings:notifications", '\u{EA8F}', &["alerts", "do not disturb", "banners"]),
    page("Power & battery", "ms-settings:powersleep", '\u{E7E8}', &["sleep", "battery", "energy", "power mode", "screen off"]),
    page("Storage", "ms-settings:storagesense", '\u{EDA2}', &["disk", "drive", "space", "cleanup", "storage sense"]),
    page("Multitasking", "ms-settings:multitasking", '\u{E7C4}', &["snap", "alt tab", "virtual desktops"]),
    page("Activation", "ms-settings:activation", '\u{E930}', &["product key", "license", "edition"]),
    page("Troubleshoot", "ms-settings:troubleshoot", '\u{E90F}', &["fix", "problems"]),
    page("Recovery", "ms-settings:recovery", '\u{EBC4}', &["reset", "restore", "reinstall", "advanced startup"]),
    page("Clipboard", "ms-settings:clipboard", '\u{F0E3}', &["clipboard history", "copy", "paste"]),
    page("Remote Desktop", "ms-settings:remotedesktop", '\u{E703}', &["rdp", "remote"]),
    page("For developers", "ms-settings:developers", '\u{EC7A}', &["developer mode", "dev"]),
    page("About", "ms-settings:about", '\u{E946}', &["system info", "pc name", "rename", "specs", "version", "device specifications"]),
    // Devices
    page("Bluetooth & devices", "ms-settings:bluetooth", '\u{E702}', &["pair", "wireless devices", "headset"]),
    page("Printers & scanners", "ms-settings:printers", '\u{E749}', &["print", "scanner"]),
    page("Mouse", "ms-settings:mousetouchpad", '\u{E962}', &["pointer", "cursor", "scroll", "buttons"]),
    page("Touchpad", "ms-settings:devices-touchpad", '\u{EFA5}', &["trackpad", "gestures"]),
    page("Pen & Windows Ink", "ms-settings:pen", '\u{EDC6}', &["stylus", "ink"]),
    page("Typing", "ms-settings:typing", '\u{E765}', &["keyboard", "autocorrect", "spelling", "touch keyboard"]),
    page("AutoPlay", "ms-settings:autoplay", '\u{EC57}', &["usb drive", "removable"]),
    page("USB", "ms-settings:usb", '\u{E88E}', &["usb devices"]),
    page("Cameras", "ms-settings:camera", '\u{E722}', &["webcam"]),
    // Network
    page("Network & internet", "ms-settings:network-status", '\u{E774}', &["internet", "connection", "network status"]),
    page("Wi-Fi", "ms-settings:network-wifi", '\u{E701}', &["wireless", "wlan", "hotspot networks"]),
    page("Ethernet", "ms-settings:network-ethernet", '\u{E839}', &["cable", "lan", "wired"]),
    page("VPN", "ms-settings:network-vpn", '\u{E705}', &["virtual private network"]),
    page("Mobile hotspot", "ms-settings:network-mobilehotspot", '\u{E88A}', &["share internet", "tethering"]),
    page("Airplane mode", "ms-settings:network-airplanemode", '\u{E709}', &["flight mode"]),
    page("Proxy", "ms-settings:network-proxy", '\u{E968}', &["proxy server"]),
    // Personalisation
    page("Personalization", "ms-settings:personalization", '\u{E771}', &["customize", "look"]),
    page("Background", "ms-settings:personalization-background", '\u{EB9F}', &["wallpaper", "desktop picture", "slideshow"]),
    page("Colors", "ms-settings:colors", '\u{EB42}', &["dark mode", "light mode", "accent color", "transparency effects", "theme"]),
    page("Themes", "ms-settings:themes", '\u{E790}', &["theme", "desktop icons", "cursor"]),
    page("Lock screen", "ms-settings:lockscreen", '\u{EE3F}', &["lock screen picture", "screen saver"]),
    page("Start", "ms-settings:personalization-start", '\u{ECA5}', &["start menu"]),
    page("Taskbar", "ms-settings:taskbar", '\u{E90E}', &["system tray", "taskbar alignment", "notification area"]),
    page("Fonts", "ms-settings:fonts", '\u{E8D2}', &["typeface", "install font"]),
    // Apps
    page("Installed apps", "ms-settings:appsfeatures", '\u{E71D}', &["uninstall", "remove", "programs", "apps & features"]),
    page("Default apps", "ms-settings:defaultapps", '\u{E7AC}', &["browser", "file associations", "open with"]),
    page("Startup apps", "ms-settings:startupapps", '\u{E7B5}', &["autostart", "start with windows", "boot"]),
    page("Optional features", "ms-settings:optionalfeatures", '\u{E74C}', &["add feature", "windows features"]),
    // Accounts
    page("Your info", "ms-settings:yourinfo", '\u{E77B}', &["account", "profile picture", "microsoft account"]),
    page("Sign-in options", "ms-settings:signinoptions", '\u{E8D7}', &["password", "pin", "windows hello", "fingerprint", "face"]),
    page("Email & accounts", "ms-settings:emailandaccounts", '\u{E715}', &["mail accounts", "work account"]),
    // Time and language
    page("Date & time", "ms-settings:dateandtime", '\u{EC92}', &["clock", "time zone", "timezone"]),
    page("Language & region", "ms-settings:regionlanguage", '\u{F2B7}', &["keyboard layout", "input language", "region", "format"]),
    page("Speech", "ms-settings:speech", '\u{E720}', &["voice", "speech recognition"]),
    // Gaming and accessibility
    page("Game Mode", "ms-settings:gaming-gamemode", '\u{E7FC}', &["gaming", "games"]),
    page("Accessibility", "ms-settings:easeofaccess", '\u{E776}', &["ease of access"]),
    page("Text size", "ms-settings:easeofaccess-display", '\u{E8D3}', &["font size", "bigger text"]),
    page("Visual effects", "ms-settings:easeofaccess-visualeffects", '\u{E7B3}', &["animation effects", "transparency", "scrollbars"]),
    page("Narrator", "ms-settings:easeofaccess-narrator", '\u{ED4D}', &["screen reader"]),
    page("Magnifier", "ms-settings:easeofaccess-magnifier", '\u{E71E}', &["zoom", "magnify"]),
    // Privacy, security and updates
    page("Privacy & security", "ms-settings:privacy", '\u{EA18}', &["privacy", "permissions"]),
    page("Windows Security", "ms-settings:windowsdefender", '\u{E83D}', &["antivirus", "defender", "firewall", "virus"]),
    page("Location", "ms-settings:privacy-location", '\u{E81D}', &["gps", "location services"]),
    page("Camera access", "ms-settings:privacy-webcam", '\u{E722}', &["camera permissions", "webcam privacy"]),
    page("Microphone access", "ms-settings:privacy-microphone", '\u{E720}', &["microphone permissions", "mic privacy"]),
    page("Windows Update", "ms-settings:windowsupdate", '\u{E895}', &["updates", "update", "patch", "upgrade"]),
    page("Update history", "ms-settings:windowsupdate-history", '\u{E81C}', &["installed updates"]),
    page("Backup", "ms-settings:backup", '\u{EA35}', &["onedrive backup", "file history"]),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_page_is_a_settings_uri_listed_once() {
        let mut uris = std::collections::HashSet::new();
        let mut names = std::collections::HashSet::new();
        for page in SETTINGS_PAGES {
            assert!(page.uri.starts_with("ms-settings:"), "{}", page.uri);
            assert!(page.uri.chars().all(|c| c.is_ascii_alphanumeric() || c == ':' || c == '-'), "{}", page.uri);
            assert!(uris.insert(page.uri), "duplicate {}", page.uri);
            assert!(names.insert(page.name), "duplicate {}", page.name);
            // Segoe Fluent Icons keeps its glyphs in the Private Use Area.
            assert!(('\u{E000}'..='\u{F8FF}').contains(&page.glyph), "{}", page.name);
        }
        assert!(SETTINGS_PAGES.len() >= 40);
    }
}
