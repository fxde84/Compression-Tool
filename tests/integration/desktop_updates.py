"""Check the real update notice with deterministic GitHub responses in WebView2."""
import json
from pathlib import Path

from playwright.sync_api import expect


LATEST = "https://api.github.com/repos/fxde84/FX-Compress-and-Convert/releases/latest"


def exercise(page):
    config = Path(__file__).resolve().parents[2] / "apps/desktop/src-tauri/tauri.conf.json"
    installed = json.loads(config.read_text(encoding="utf-8"))["version"]
    newer = f"{int(installed.split('.')[0]) + 1}.0.0"
    notice = page.locator("#update-notice")
    language = page.locator("#language")
    language.select_option("de")

    def start_with(tag, *, draft=False, prerelease=False, status=200, offline=False):
        def answer(route):
            if offline:
                route.abort("internetdisconnected")
            else:
                route.fulfill(status=status, headers={"Access-Control-Allow-Origin": "*"},
                              json={"tag_name": tag, "draft": draft, "prerelease": prerelease})

        page.route(LATEST, answer)
        try:
            with page.expect_request(LATEST):
                page.reload()
            page.wait_for_load_state("networkidle")
        finally:
            page.unroute(LATEST, answer)

    for tag in [f"v{installed}", "v0.0.0", "nightly"]:
        start_with(tag)
        expect(notice).to_be_hidden()
    for options in [{"draft": True}, {"prerelease": True}, {"status": 403}, {"offline": True}]:
        start_with(f"v{newer}", **options)
        expect(notice).to_be_hidden()
        expect(page.get_by_role("tab", name="Bilder")).to_be_enabled()

    start_with(f"v{newer}")
    expect(notice).to_contain_text(f"Version {newer} ist verfügbar.")
    expect(notice.get_by_role("button", name="Download öffnen")).to_be_visible()
    language.select_option("en")
    expect(notice).to_contain_text(f"Version {newer} is available.")
    notice.get_by_role("button", name="Later").click()
    expect(notice).to_be_hidden()

    start_with(f"v{newer}")
    # Record only the final handoff so the test never opens the user's browser.
    page.evaluate("""() => {
        const original = window.fetch;
        window.fetch = async (url, options) => {
            if (new URL(url, location.href).pathname !== '/open_release_page')
                return original(url, options);
            window.requestedRelease = JSON.parse(options.body).tag;
            return new Response('true', {headers: {'Content-Type': 'application/json', 'Tauri-Response': 'ok'}});
        };
    }""")
    notice.get_by_role("button", name="Open download").click()
    expect(notice).to_be_hidden()
    assert page.evaluate("window.requestedRelease") == f"v{newer}"
    language.select_option("de")
    print("Update-Hinweis in Deutsch und Englisch, Versionsvergleich, Offline-Start und Release-Auswahl geprüft.", flush=True)
