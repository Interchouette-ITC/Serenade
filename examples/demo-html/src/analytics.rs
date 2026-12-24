//! Public-page GA4 bootstrap and consent banner. Admin documents omit both.

/// Consent banner shown until the visitor accepts or declines analytics cookies.
pub const BANNER_HTML: &str = r#"<div class="consent-banner" role="dialog" aria-labelledby="consent-banner-title" aria-live="polite">
  <div class="consent-banner__copy">
    <p id="consent-banner-title">This site uses analytics cookies to understand how Serenade is used.</p>
    <p class="consent-banner__error" hidden>This browser did not save the analytics cookie. Decline to continue without analytics, or allow cookies and try Accept again.</p>
  </div>
  <div class="consent-banner__actions">
    <button type="button" class="consent-banner__decline">Decline</button>
    <button type="button" class="consent-banner__accept">Accept</button>
  </div>
</div>"#;

/// Inline bootstrap loaded on public `MyFeed` documents.
pub const HEAD_SCRIPT: &str = r#"<script>
  (function () {
    var host = location.hostname;
    if (host === "localhost" || host === "127.0.0.1" || host.endsWith(".onrender.com")) {
      return;
    }
    var analyticsHost =
      host === "serenade.rs" || host.endsWith(".serenade.rs");
    if (!analyticsHost) {
      return;
    }
    if (location.pathname.indexOf("/admin") === 0) {
      return;
    }

    function readConsent() {
      var parts = document.cookie.split(";");
      for (var i = 0; i !== parts.length; i++) {
        var part = parts[i].trim();
        if (part.indexOf("itc_consent=") === 0) {
          return part.slice(12);
        }
      }
      return "";
    }

    function writeConsent(value) {
      document.cookie =
        "itc_consent=" +
        value +
        "; Domain=.serenade.rs; Path=/; Max-Age=31536000; SameSite=Lax; Secure";
      return readConsent() === value;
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
      return hostname === "serenade.rs" || hostname.endsWith(".serenade.rs");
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
    loader.src = "https://www.googletagmanager.com/gtag/js?id=G-LX5NNQER1V";
    document.head.appendChild(loader);

    gtag("js", new Date());
    gtag("set", "page_location", analyticsLocation(location.href));
    gtag(
      "set",
      "page_referrer",
      document.referrer ? analyticsLocation(document.referrer) : "",
    );
    gtag("config", "G-LX5NNQER1V", {
      cookie_domain: "serenade.rs",
      send_page_view: false,
    });
    sendEvent("page_view", { site_section: site_section });
    if (/^\/posts\/\d+\/?$/.test(location.pathname)) {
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
        writeConsent("granted");
        pageConsent = "granted";
        applyConsent("granted");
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
      var localeMatch = url.pathname.match(/^\/locale\/(en|fr)\/?$/);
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
        if (actionUrl.pathname.replace(/\/+$/, "") === "/search") {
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
  })();
</script>"#;
