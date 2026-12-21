//! Windows Settings pages Beeline can open directly. Windows has no supported
//! way to list them, so this is a curated list of documented `ms-settings:`
//! URIs with their Windows 11 names and extra search words.

pub struct SettingsPage {
    /// Name as Windows 11 shows it.
    pub name: &'static str,
    /// Documented `ms-settings:` URI.
    pub uri: &'static str,
    pub keywords: &'static [&'static str],
}

const fn page(name: &'static str, uri: &'static str, keywords: &'static [&'static str]) -> SettingsPage {
    SettingsPage { name, uri, keywords }
}

pub const SETTINGS_PAGES: &[SettingsPage] = &[
    // System
    page("Display", "ms-settings:display", &["screen", "monitor", "resolution", "brightness", "scale", "hdr"]),
    page("Night light", "ms-settings:nightlight", &["blue light", "warm", "eye"]),
    page("Graphics", "ms-settings:display-advancedgraphics", &["gpu", "graphics card"]),
    page("Sound", "ms-settings:sound", &["audio", "volume", "speakers", "headphones", "microphone", "output", "input"]),
    page("Volume mixer", "ms-settings:apps-volume", &["app volume", "audio"]),
    page("Notifications", "ms-settings:notifications", &["alerts", "do not disturb", "banners"]),
    page("Power & battery", "ms-settings:powersleep", &["sleep", "battery", "energy", "power mode", "screen off"]),
    page("Storage", "ms-settings:storagesense", &["disk", "drive", "space", "cleanup", "storage sense"]),
    page("Multitasking", "ms-settings:multitasking", &["snap", "alt tab", "virtual desktops"]),
    page("Activation", "ms-settings:activation", &["product key", "license", "edition"]),
    page("Troubleshoot", "ms-settings:troubleshoot", &["fix", "problems"]),
    page("Recovery", "ms-settings:recovery", &["reset", "restore", "reinstall", "advanced startup"]),
    page("Clipboard", "ms-settings:clipboard", &["clipboard history", "copy", "paste"]),
    page("Remote Desktop", "ms-settings:remotedesktop", &["rdp", "remote"]),
    page("For developers", "ms-settings:developers", &["developer mode", "dev"]),
    page("About", "ms-settings:about", &["system info", "pc name", "rename", "specs", "version", "device specifications"]),
    // Devices
    page("Bluetooth & devices", "ms-settings:bluetooth", &["pair", "wireless devices", "headset"]),
    page("Printers & scanners", "ms-settings:printers", &["print", "scanner"]),
    page("Mouse", "ms-settings:mousetouchpad", &["pointer", "cursor", "scroll", "buttons"]),
    page("Touchpad", "ms-settings:devices-touchpad", &["trackpad", "gestures"]),
    page("Pen & Windows Ink", "ms-settings:pen", &["stylus", "ink"]),
    page("Typing", "ms-settings:typing", &["keyboard", "autocorrect", "spelling", "touch keyboard"]),
    page("AutoPlay", "ms-settings:autoplay", &["usb drive", "removable"]),
    page("USB", "ms-settings:usb", &["usb devices"]),
    page("Cameras", "ms-settings:camera", &["webcam"]),
    // Network
    page("Network & internet", "ms-settings:network-status", &["internet", "connection", "network status"]),
    page("Wi-Fi", "ms-settings:network-wifi", &["wireless", "wlan", "hotspot networks"]),
    page("Ethernet", "ms-settings:network-ethernet", &["cable", "lan", "wired"]),
    page("VPN", "ms-settings:network-vpn", &["virtual private network"]),
    page("Mobile hotspot", "ms-settings:network-mobilehotspot", &["share internet", "tethering"]),
    page("Airplane mode", "ms-settings:network-airplanemode", &["flight mode"]),
    page("Proxy", "ms-settings:network-proxy", &["proxy server"]),
    // Personalisation
    page("Personalization", "ms-settings:personalization", &["customize", "look"]),
    page("Background", "ms-settings:personalization-background", &["wallpaper", "desktop picture", "slideshow"]),
    page("Colors", "ms-settings:colors", &["dark mode", "light mode", "accent color", "transparency effects", "theme"]),
    page("Themes", "ms-settings:themes", &["theme", "desktop icons", "cursor"]),
    page("Lock screen", "ms-settings:lockscreen", &["lock screen picture", "screen saver"]),
    page("Start", "ms-settings:personalization-start", &["start menu"]),
    page("Taskbar", "ms-settings:taskbar", &["system tray", "taskbar alignment", "notification area"]),
    page("Fonts", "ms-settings:fonts", &["typeface", "install font"]),
    // Apps
    page("Installed apps", "ms-settings:appsfeatures", &["uninstall", "remove", "programs", "apps & features"]),
    page("Default apps", "ms-settings:defaultapps", &["browser", "file associations", "open with"]),
    page("Startup apps", "ms-settings:startupapps", &["autostart", "start with windows", "boot"]),
    page("Optional features", "ms-settings:optionalfeatures", &["add feature", "windows features"]),
    // Accounts
    page("Your info", "ms-settings:yourinfo", &["account", "profile picture", "microsoft account"]),
    page("Sign-in options", "ms-settings:signinoptions", &["password", "pin", "windows hello", "fingerprint", "face"]),
    page("Email & accounts", "ms-settings:emailandaccounts", &["mail accounts", "work account"]),
    // Time and language
    page("Date & time", "ms-settings:dateandtime", &["clock", "time zone", "timezone"]),
    page("Language & region", "ms-settings:regionlanguage", &["keyboard layout", "input language", "region", "format"]),
    page("Speech", "ms-settings:speech", &["voice", "speech recognition"]),
    // Gaming and accessibility
    page("Game Mode", "ms-settings:gaming-gamemode", &["gaming", "games"]),
    page("Accessibility", "ms-settings:easeofaccess", &["ease of access"]),
    page("Text size", "ms-settings:easeofaccess-display", &["font size", "bigger text"]),
    page("Visual effects", "ms-settings:easeofaccess-visualeffects", &["animation effects", "transparency", "scrollbars"]),
    page("Narrator", "ms-settings:easeofaccess-narrator", &["screen reader"]),
    page("Magnifier", "ms-settings:easeofaccess-magnifier", &["zoom", "magnify"]),
    // Privacy, security and updates
    page("Privacy & security", "ms-settings:privacy", &["privacy", "permissions"]),
    page("Windows Security", "ms-settings:windowsdefender", &["antivirus", "defender", "firewall", "virus"]),
    page("Location", "ms-settings:privacy-location", &["gps", "location services"]),
    page("Camera access", "ms-settings:privacy-webcam", &["camera permissions", "webcam privacy"]),
    page("Microphone access", "ms-settings:privacy-microphone", &["microphone permissions", "mic privacy"]),
    page("Windows Update", "ms-settings:windowsupdate", &["updates", "update", "patch", "upgrade"]),
    page("Update history", "ms-settings:windowsupdate-history", &["installed updates"]),
    page("Backup", "ms-settings:backup", &["onedrive backup", "file history"]),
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
        }
        assert!(SETTINGS_PAGES.len() >= 40);
    }
}
