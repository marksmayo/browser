//! Trackers are not asked for anything: what a page of one site would bring in from a host
//! known to follow people from site to site is refused before any request is made.
use std::sync::atomic::AtomicBool;
use url::Url;

/// Set by `--allow-trackers`. (The user's own choice is one of the `settings`, which ask this too.)
pub static ALLOWED: AtomicBool = AtomicBool::new(false);

/// Hosts that follow people across sites, each with everything under it. Analytics, advertising
/// exchanges and their measuring, and the "pixels" of the social networks; not the hosts that serve
/// what a page shows (fonts, libraries, videos, sign-in, consent notices or reports of errors).
const HOSTS: &[&str] = &[
    "2mdn.net", "2o7.net", "3lift.com", "adform.net", "adjust.com", "adnxs.com", "adroll.com", "ads-twitter.com", "ads.linkedin.com", "adsafeprotected.com",
    "adsrvr.org", "adsymptotic.com", "advertising.com", "agkn.com", "amazon-adsystem.com", "amplitude.com", "analytics.google.com", "analytics.tiktok.com",
    "analytics.twitter.com", "analytics.yahoo.com", "app-measurement.com", "appsflyer.com", "atdmt.com", "bat.bing.com", "bidswitch.net", "bing.com/bat",
    "bluekai.com", "bounceexchange.com", "branch.io", "casalemedia.com", "chartbeat.com", "chartbeat.net", "clarity.ms", "connect.facebook.net", "contextweb.com",
    "crazyegg.com", "criteo.com", "criteo.net", "crwdcntrl.net", "ct.pinterest.com", "demdex.net", "dotomi.com", "doubleclick.net", "doubleverify.com",
    "everesttech.net", "exelator.com", "eyeota.net", "facebook.com/tr", "fullstory.com", "google-analytics.com", "googleadservices.com", "googlesyndication.com",
    "googletagmanager.com", "googletagservices.com", "gumgum.com", "heapanalytics.com", "histats.com", "hotjar.com", "hotjar.io", "id5-sync.com", "imrworldwide.com",
    "indexww.com", "inspectlet.com", "krxd.net", "liadm.com", "lijit.com", "luckyorange.com", "mathtag.com", "mc.yandex.ru", "media.net", "mixpanel.com", "ml314.com",
    "moatads.com", "mookie1.com", "mouseflow.com", "mxpnl.com", "newrelic.com", "nr-data.net", "omtrdc.net", "openx.net", "optimizely.com", "outbrain.com",
    "parsely.com", "pixel.wp.com", "px.ads.linkedin.com", "pubmatic.com", "quantcount.com", "quantserve.com", "rfihub.com", "rlcdn.com", "rubiconproject.com",
    "sc-static.net", "scorecardresearch.com", "segment.com", "segment.io", "serving-sys.com", "sharethis.com", "sharethrough.com", "simpli.fi", "smartadserver.com",
    "snap.licdn.com", "sonobi.com", "spotxchange.com", "statcounter.com", "stats.wp.com", "taboola.com", "tapad.com", "teads.tv", "tealiumiq.com", "tiqcdn.com",
    "top-fwz1.mail.ru", "tr.snapchat.com", "tremorhub.com", "turn.com", "yieldmo.com", "zemanta.com",
];

/// Is this an address at one of them?
pub fn tracks(url: &Url) -> bool {
    let Some(host) = url.host_str() else { return false };
    HOSTS.iter().any(|entry| {
        // An entry may name the path a host tracks under, where the rest of it is in honest use.
        let (name, path) = entry.split_once('/').map_or((*entry, None), |(n, p)| (n, Some(p)));
        let under = host.strip_suffix(name).is_some_and(|rest| rest.is_empty() || rest.ends_with('.'));
        under && path.is_none_or(|p| url.path()[1..].split('/').next() == Some(p))
    })
}

/// May a page bring this in? Not from a tracker of another site than its own.
pub fn refused(page: Option<&Url>, url: &Url) -> bool {
    let Some(page) = page.filter(|p| matches!(p.scheme(), "http" | "https")) else { return false };
    tracks(url) && crate::settings::on("trackers") && !crate::cookies::same_site(page, url)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(s: &str) -> Url {
        Url::parse(s).unwrap()
    }

    #[test]
    fn trackers_are_known_by_host_and_sometimes_by_path() {
        assert!(tracks(&at("https://doubleclick.net/x")));
        assert!(tracks(&at("https://stats.g.doubleclick.net/collect?a=1")));
        assert!(tracks(&at("http://WWW.Google-Analytics.com/analytics.js")));
        // A name that only ends the same is another host.
        assert!(!tracks(&at("https://notdoubleclick.net/x")));
        assert!(!tracks(&at("https://doubleclick.net.example.com/x")));
        // Where the rest of a host is in honest use, only the path that tracks is refused.
        assert!(tracks(&at("https://www.facebook.com/tr?id=1")));
        assert!(tracks(&at("https://www.facebook.com/tr/")));
        assert!(!tracks(&at("https://www.facebook.com/")));
        assert!(!tracks(&at("https://www.facebook.com/trends")));
        assert!(!tracks(&at("https://www.facebook.com/page/tr")));
        assert!(tracks(&at("https://bing.com/bat")) && tracks(&at("https://bat.bing.com/x")) && !tracks(&at("https://www.bing.com/search")));
        assert!(!tracks(&at("data:text/plain,doubleclick.net")));
        assert!(!tracks(&at("https://example.com/doubleclick.net")));
    }

    #[test]
    fn a_tracker_is_refused_only_to_other_sites() {
        let ad = at("https://ad.doubleclick.net/pixel.gif");
        assert!(refused(Some(&at("https://news.example/story")), &ad));
        assert!(refused(Some(&at("http://news.example/story")), &ad));
        // Its own pages may use it, and so may what is not a page of the web.
        assert!(!refused(Some(&at("https://www.doubleclick.net/")), &ad));
        assert!(!refused(Some(&at("about:blank")), &ad));
        assert!(!refused(Some(&at("file:///C:/page.html")), &ad));
        assert!(!refused(None, &ad));
        assert!(!refused(Some(&at("https://news.example/story")), &at("https://cdn.example.net/lib.js")));
    }
}
