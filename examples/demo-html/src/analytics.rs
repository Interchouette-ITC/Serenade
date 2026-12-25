//! Public-page GA4 bootstrap and consent banner. Admin documents omit both.

use serenade_http::Request;

const SERENADE_BANNER: &str = r#"<div class="consent-banner" role="dialog" aria-labelledby="consent-banner-title" aria-live="polite">
  <img class="consent-banner__cat" src="/serenade-consent-cat.png" alt="" width="96" height="182" />
  <div class="consent-banner__copy">
    <p id="consent-banner-title">Analytics cookies show us how Serenade is cuddled. Want a bite?</p>
    <p class="consent-banner__error" hidden>This browser did not save the analytics cookie. Decline to continue without analytics, or allow cookies and try Accept again.</p>
  </div>
  <div class="consent-banner__actions">
    <button type="button" class="consent-banner__decline">Decline</button>
    <button type="button" class="consent-banner__accept">Accept</button>
  </div>
</div>"#;

const ITC_BANNER: &str = r#"<div class="consent-banner consent-banner--itc" role="dialog" aria-labelledby="consent-banner-title" aria-live="polite">
  <img class="consent-banner__ferris" src="/Ferris-cookies.png" alt="" width="148" height="94" />
  <div class="consent-banner__copy">
    <p id="consent-banner-title" class="consent-banner__joke">Want a bite? Want a byte?</p>
    <p>Ferris baked analytics cookies.</p>
    <p class="consent-banner__error" hidden>This browser did not save the analytics cookie. Decline to continue without analytics, or allow cookies and try Accept again.</p>
  </div>
  <div class="consent-banner__actions">
    <button type="button" class="consent-banner__decline">Decline</button>
    <button type="button" class="consent-banner__accept">Accept</button>
  </div>
</div>"#;

/// Hostname from the `Host` header, without a port.
#[must_use]
pub fn request_host(request: &Request) -> String {
    normalize_host(request.headers().get("host").unwrap_or(""))
}

fn normalize_host(raw: &str) -> String {
    let trimmed = raw.trim();
    let host = trimmed.strip_prefix('[').map_or_else(
        || trimmed.split(':').next().unwrap_or(trimmed),
        |rest| rest.split(']').next().unwrap_or(rest),
    );
    host.to_ascii_lowercase()
}

fn is_itc_host(host: &str) -> bool {
    host == "interchouette.net" || host.ends_with(".interchouette.net")
}

/// Consent banner for the request host. Missing or unknown hosts keep the Serenade banner.
#[must_use]
pub fn banner_html(host: &str) -> &'static str {
    if is_itc_host(&normalize_host(host)) {
        ITC_BANNER
    } else {
        SERENADE_BANNER
    }
}

/// Inline bootstrap loaded on public `MyFeed` documents.
pub const HEAD_SCRIPT: &str = r#"<script>
  (function () {
    var host = location.hostname;
    if (host === "localhost" || host === "127.0.0.1" || host.endsWith(".onrender.com")) {
      return;
    }
    var serenadeHost =
      host === "serenade.rs" || host.endsWith(".serenade.rs");
    var itcHost =
      host === "interchouette.net" || host.endsWith(".interchouette.net");
    if (!serenadeHost && !itcHost) {
      return;
    }
    if (location.pathname.indexOf("/admin") === 0) {
      return;
    }

    var measurementId = itcHost ? "G-TGZKWJK2D3" : "G-LX5NNQER1V";
    var cookieRoot = itcHost ? "interchouette.net" : "serenade.rs";
    var cookieDomain = "." + cookieRoot;

    function readConsent() {
      var parts = document.cookie.split(";");
      var value = "";
      for (var i = 0; i !== parts.length; i++) {
        var part = parts[i].trim();
        if (part.indexOf("itc_consent=") === 0) {
          var candidate = part.slice(12);
          if (candidate === "granted" || candidate === "denied") {
            value = candidate;
          }
        }
      }
      if (value) {
        mirrorStored(value);
        return value;
      }
      if (!itcHost) {
        return "";
      }
      var fallback = storedChoice();
      if (fallback && writeConsent(fallback)) {
        return fallback;
      }
      return "";
    }

    function storedChoice() {
      try {
        var stored = localStorage.getItem("ic.consent.v1");
        if (stored === "accepted") {
          return "granted";
        }
        if (stored === "rejected") {
          return "denied";
        }
      } catch (error) {}
      return "";
    }

    function mirrorStored(value) {
      if (!itcHost) {
        return;
      }
      try {
        localStorage.setItem(
          "ic.consent.v1",
          value === "granted" ? "accepted" : "rejected",
        );
      } catch (error) {}
    }

    function writeConsent(value) {
      document.cookie = "itc_consent=; Path=/; Max-Age=0";
      document.cookie =
        "itc_consent=" +
        value +
        "; Domain=" +
        cookieDomain +
        "; Path=/; Max-Age=31536000; SameSite=Lax; Secure";
      var parts = document.cookie.split(";");
      var stored = "";
      for (var i = 0; i !== parts.length; i++) {
        var part = parts[i].trim();
        if (part.indexOf("itc_consent=") === 0) {
          var candidate = part.slice(12);
          if (candidate === "granted" || candidate === "denied") {
            stored = candidate;
          }
        }
      }
      if (stored === value) {
        mirrorStored(value);
        return true;
      }
      return false;
    }

    var pageConsent = "";

    function setConsentSaveError(show) {
      var node = document.querySelector(".consent-banner__error");
      if (!node) {
        return;
      }
      node.hidden = !show;
    }

    function applyConsent(value) {
      if (value === "granted") {
        setConsentSaveError(false);
        gtag("consent", "update", { analytics_storage: "granted" });
        document.documentElement.classList.remove("itc-consent-needed");
        return;
      }
      if (value === "denied") {
        setConsentSaveError(false);
        gtag("consent", "update", { analytics_storage: "denied" });
        document.documentElement.classList.remove("itc-consent-needed");
        return;
      }
      gtag("consent", "update", { analytics_storage: "denied" });
      document.documentElement.classList.add("itc-consent-needed");
    }

    function syncConsent() {
      var value = readConsent();
      if (value === "granted" || value === "denied") {
        pageConsent = value;
        applyConsent(value);
        return;
      }
      pageConsent = "";
      applyConsent("");
    }

    function analyticsLocation(href) {
      try {
        var parsed = new URL(href, location.href);
        return parsed.origin + parsed.pathname;
      } catch (error) {
        return location.origin + location.pathname;
      }
    }

    function pageSection(pathname) {
      var path = pathname.replace(/^\/+|\/+$/g, "");
      if (path === "getting-started") {
        return "getting-started";
      }
      if (path === "architecture") {
        return "architecture";
      }
      if (path === "components") {
        return "components";
      }
      return "home";
    }

    function siteSection(hostname, pathname) {
      if (hostname === "docs.serenade.rs") {
        return "docs";
      }
      if (hostname === "myfeed.serenade.rs") {
        return "myfeed";
      }
      if (hostname === "mcp.serenade.rs") {
        return "mcp";
      }
      if (hostname === "serenade.rs") {
        return pageSection(pathname);
      }
      var subdomain = hostname.split(".")[0] || "";
      if (subdomain === "docs") {
        return "docs";
      }
      if (subdomain === "myfeed") {
        return "myfeed";
      }
      if (subdomain === "mcp") {
        return "mcp";
      }
      return pageSection(pathname);
    }

    function isSiteHost(hostname) {
      return hostname === cookieRoot || hostname.endsWith("." + cookieRoot);
    }

    function hostIs(hostname, domain) {
      return hostname === domain || hostname.endsWith("." + domain);
    }

    function linkDomain(hostname) {
      var name = hostname.replace(/^www\./, "");
      if (hostIs(name, "github.com")) {
        return "github";
      }
      if (hostIs(name, "crates.io")) {
        return "crates.io";
      }
      if (hostIs(name, "docs.rs")) {
        return "docs.rs";
      }
      if (hostIs(name, "interchouette.net")) {
        return "interchouette.net";
      }
      if (hostIs(name, "rust.contact")) {
        return "rust.contact";
      }
      if (hostIs(name, "leptos.dev")) {
        return "leptos.dev";
      }
      return "";
    }

    function sendEvent(name, params) {
      if (typeof gtag !== "function") {
        return;
      }
      gtag("event", name, params);
    }

    var site_section = "myfeed";
    var consent = readConsent();
    if (consent === "granted" || consent === "denied") {
      pageConsent = consent;
    } else {
      document.documentElement.classList.add("itc-consent-needed");
    }

    window.dataLayer = window.dataLayer || [];
    function gtag() {
      window.dataLayer.push(arguments);
    }
    window.gtag = gtag;

    gtag("consent", "default", {
      analytics_storage: "denied",
      ad_storage: "denied",
      ad_user_data: "denied",
      ad_personalization: "denied",
      wait_for_update: 500,
    });
    if (consent === "granted" || consent === "denied") {
      applyConsent(consent);
    }

    var loader = document.createElement("script");
    loader.async = true;
    loader.src = "https://www.googletagmanager.com/gtag/js?id=" + measurementId;
    document.head.appendChild(loader);

    gtag("js", new Date());
    gtag("set", "page_location", analyticsLocation(location.href));
    gtag(
      "set",
      "page_referrer",
      document.referrer ? analyticsLocation(document.referrer) : "",
    );
    gtag("config", measurementId, {
      cookie_domain: cookieRoot,
      send_page_view: false,
    });
    sendEvent("page_view", { site_section: site_section });
    var basePath = (document.body && document.body.getAttribute("data-base-path")) || "";
    function stripBase(pathname) {
      if (basePath && pathname.indexOf(basePath + "/") === 0) {
        return pathname.slice(basePath.length);
      }
      return pathname;
    }
    if (/^\/posts\/\d+\/?$/.test(stripBase(location.pathname))) {
      sendEvent("post_open", { site_section: site_section });
    }

    document.addEventListener("myfeed:feed-page", function () {
      sendEvent("feed_page", { site_section: site_section });
    });

    document.addEventListener("click", function (event) {
      var target = event.target;
      if (!target || !target.closest) {
        return;
      }
      if (target.closest(".consent-banner__accept")) {
        if (writeConsent("granted")) {
          pageConsent = "granted";
          applyConsent("granted");
        } else {
          pageConsent = "";
          gtag("consent", "update", { analytics_storage: "denied" });
          setConsentSaveError(true);
        }
        return;
      }
      if (target.closest(".consent-banner__decline")) {
        writeConsent("denied");
        pageConsent = "denied";
        applyConsent("denied");
        return;
      }
      var anchor = target.closest("a");
      if (!anchor) {
        return;
      }
      var href = anchor.getAttribute("href");
      if (!href) {
        return;
      }
      var url;
      try {
        url = new URL(href, location.href);
      } catch (error) {
        return;
      }
      var localeMatch = stripBase(url.pathname).match(/^\/locale\/(en|fr|nl|ru|uk)\/?$/);
      if (localeMatch && url.origin === location.origin) {
        sendEvent("locale_switch", {
          site_section: site_section,
          locale: localeMatch[1],
        });
        return;
      }
      if (isSiteHost(url.hostname)) {
        if (url.hostname === host) {
          return;
        }
        var to_section = siteSection(url.hostname, url.pathname);
        if (to_section !== site_section) {
          sendEvent("section_nav_click", {
            site_section: site_section,
            to_section: to_section,
          });
        }
        return;
      }
      var outbound = linkDomain(url.hostname);
      if (outbound) {
        sendEvent("outbound_click", {
          site_section: site_section,
          link_domain: outbound,
        });
      }
    });

    document.addEventListener("submit", function (event) {
      var form = event.target;
      if (!form || !form.getAttribute) {
        return;
      }
      var action = form.getAttribute("action") || "";
      try {
        var actionUrl = new URL(action, location.href);
        if (stripBase(actionUrl.pathname).replace(/\/+$/, "") === "/search") {
          sendEvent("feed_search", { site_section: site_section });
        }
      } catch (error) {}
    });

    document.addEventListener("visibilitychange", function () {
      if (document.visibilityState === "visible") {
        syncConsent();
      }
    });
    window.addEventListener("focus", syncConsent);
    window.addEventListener("pageshow", syncConsent);
  })();
</script>"#;
