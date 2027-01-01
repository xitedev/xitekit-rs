//! The browser, the system and the kind of device behind a `User-Agent` header (D254 item 2).

use xitekit_core::auth::{SignInClient, SignInDevice};

/// Browsers built on another one's engine that carry its token too: shown as unknown instead of
/// under the other one's name.
const OTHER_BROWSERS: [&str; 7] = [
    "YaBrowser/",
    "Vivaldi/",
    "UCBrowser/",
    "DuckDuckGo/",
    "Whale/",
    "MiuiBrowser/",
    "HeadlessChrome/",
];

/// Token and name, the more specific first: Edge, Opera and Samsung Internet also carry
/// `Chrome/`, and everything on WebKit or Blink carries `Safari/`.
const BROWSERS: [(&str, &str); 14] = [
    ("SamsungBrowser/", "Samsung Internet"),
    ("Edg/", "Edge"),
    ("EdgA/", "Edge"),
    ("EdgiOS/", "Edge"),
    ("Edge/", "Edge"),
    ("OPR/", "Opera"),
    ("OPT/", "Opera"),
    ("Opera", "Opera"),
    ("Firefox/", "Firefox"),
    ("FxiOS/", "Firefox"),
    ("CriOS/", "Chrome"),
    ("Chrome/", "Chrome"),
    ("Chromium/", "Chrome"),
    ("Version/", "Safari"),
];

/// What the `User-Agent` header says, reduced to names of a fixed list; anything else is
/// unknown. The header is the client's word: show the answer, never decide by it. No part of
/// the header is in the answer.
#[must_use]
pub fn classify_user_agent(user_agent: &str) -> SignInClient {
    let has = |token: &str| user_agent.contains(token);
    let browser = if OTHER_BROWSERS.iter().any(|token| has(token)) {
        None
    } else {
        BROWSERS
            .iter()
            .find(|(token, name)| has(token) && (*name != "Safari" || has("Safari/")))
            .map(|(_, name)| *name)
    };
    let (system, device) = if has("Windows Phone") {
        (None, SignInDevice::Phone)
    } else if has("iPad") {
        (Some("iOS"), SignInDevice::Tablet)
    } else if has("iPhone") || has("iPod") {
        (Some("iOS"), SignInDevice::Phone)
    } else if has("Android") {
        let device = if has("Mobile") {
            SignInDevice::Phone
        } else {
            SignInDevice::Tablet
        };
        (Some("Android"), device)
    } else if has("CrOS") {
        (Some("ChromeOS"), SignInDevice::Desktop)
    } else if has("Windows") {
        (Some("Windows"), SignInDevice::Desktop)
    } else if has("Macintosh") || has("Mac OS X") {
        (Some("macOS"), SignInDevice::Desktop)
    } else if has("Linux") || has("X11") {
        (Some("Linux"), SignInDevice::Desktop)
    } else {
        (None, SignInDevice::Unknown)
    };
    let mut client = SignInClient::new(device);
    if let Some(browser) = browser {
        client = client.browser(browser);
    }
    if let Some(system) = system {
        client = client.system(system);
    }
    client
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn known_browsers_and_systems() {
        use SignInDevice::{Desktop, Phone, Tablet, Unknown};
        for (agent, browser, system, device) in [
            (
                "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/140.0.0.0 Safari/537.36",
                Some("Chrome"),
                Some("macOS"),
                Desktop,
            ),
            (
                "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/18.1 Safari/605.1.15",
                Some("Safari"),
                Some("macOS"),
                Desktop,
            ),
            (
                "Mozilla/5.0 (Windows NT 10.0; Win64; x64; rv:140.0) Gecko/20100101 Firefox/140.0",
                Some("Firefox"),
                Some("Windows"),
                Desktop,
            ),
            (
                "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/140.0.0.0 Safari/537.36 Edg/140.0.0.0",
                Some("Edge"),
                Some("Windows"),
                Desktop,
            ),
            (
                "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/140.0.0.0 Safari/537.36 OPR/120.0.0.0",
                Some("Opera"),
                Some("Linux"),
                Desktop,
            ),
            (
                "Mozilla/5.0 (X11; CrOS x86_64 14541.0.0) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/140.0.0.0 Safari/537.36",
                Some("Chrome"),
                Some("ChromeOS"),
                Desktop,
            ),
            (
                "Mozilla/5.0 (iPhone; CPU iPhone OS 18_1 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) CriOS/140.0.0.0 Mobile/15E148 Safari/604.1",
                Some("Chrome"),
                Some("iOS"),
                Phone,
            ),
            (
                "Mozilla/5.0 (iPad; CPU OS 16_1 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/16.1 Mobile/15E148 Safari/604.1",
                Some("Safari"),
                Some("iOS"),
                Tablet,
            ),
            (
                "Mozilla/5.0 (Linux; Android 14; SM-S901B) AppleWebKit/537.36 (KHTML, like Gecko) SamsungBrowser/25.0 Chrome/121.0.0.0 Mobile Safari/537.36",
                Some("Samsung Internet"),
                Some("Android"),
                Phone,
            ),
            (
                "Mozilla/5.0 (Linux; Android 14; Pixel Tablet) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/140.0.0.0 Safari/537.36",
                Some("Chrome"),
                Some("Android"),
                Tablet,
            ),
            (
                "Mozilla/5.0 (Windows NT 10.0) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/140.0.0.0 YaBrowser/25.1 Safari/537.36",
                None,
                Some("Windows"),
                Desktop,
            ),
            ("curl/8.5.0", None, None, Unknown),
            ("Call Support Now", None, None, Unknown),
            ("", None, None, Unknown),
        ] {
            let client = classify_user_agent(agent);
            assert_eq!(client.browser.as_deref(), browser, "{agent}");
            assert_eq!(client.system.as_deref(), system, "{agent}");
            assert_eq!(client.device, device, "{agent}");
        }
    }
}
