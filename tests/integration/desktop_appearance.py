"""Verify the appearance preference, active jobs and output preview in the real WebView."""
from PIL import Image, ImageColor
from playwright.sync_api import expect


def luminance(rgb):
    channels = [value / 255 for value in rgb]
    linear = [v / 12.92 if v <= .04045 else ((v + .055) / 1.055) ** 2.4 for v in channels]
    return sum(v * weight for v, weight in zip(linear, (.2126, .7152, .0722)))


def readable_surface(element, dark):
    # Let Chromium resolve its computed colors, including transparent descendants,
    # before comparing the actual text and surface rather than CSS class names.
    surface, ink = element.evaluate("""el => {
        const ctx = document.createElement('canvas').getContext('2d');
        const parents = [];
        for (let node = el; node; node = node.parentElement) parents.push(node);
        const paint = color => { ctx.fillStyle = color; ctx.fillRect(0, 0, 1, 1); };
        const rgb = () => [...ctx.getImageData(0, 0, 1, 1).data].slice(0, 3);
        paint('white');
        for (const node of parents.reverse()) paint(getComputedStyle(node).backgroundColor);
        const surface = rgb();
        paint(getComputedStyle(el).color);
        return [surface, rgb()];
    }""")
    bg, fg = luminance(surface), luminance(ink)
    assert (bg < .2 if dark else bg > .6), (element, surface)
    assert (max(bg, fg) + .05) / (min(bg, fg) + .05) >= 4.5, (element, surface, ink)


def rgb(hex_color):
    return "rgb(%d, %d, %d)" % ImageColor.getrgb(hex_color)


def check_appearance(page, dark):
    surface, ink = ("#202023", "#F8F8FA") if dark else ("#FFFFFF", "#202027")
    accent = "#C0ADFF" if dark else "#5940B4"
    chooser = page.get_by_role("combobox", name="Darstellung")
    expect(page.locator("html")).to_have_css("color-scheme", "dark" if dark else "light")
    expect(page.locator("html")).to_have_css("background-color", rgb("#18181B" if dark else "#F5F5F7"))
    expect(page.get_by_role("banner")).to_have_css("background-color", rgb(surface))
    expect(page.get_by_role("banner")).to_have_css("border-bottom-color", rgb("#38383E" if dark else "#DBDBE2"))
    expect(page.locator("label[for=appearance]")).to_have_css("color", rgb("#B8B8C2" if dark else "#5B5B69"))
    expect(chooser).to_have_css("background-color", rgb("#171719" if dark else "#F0F0F3"))
    mark = page.get_by_role("img", name="FX Compress & Convert", exact=True)
    expect(mark).to_have_text("Compress & Convert")
    expect(mark).to_have_css("color", rgb(ink))
    logo = mark.locator("img:visible")
    expect(logo).to_have_count(1)
    # Fractional Windows scaling can report 28.9974 CSS pixels for a 29 px logo.
    box = logo.bounding_box()
    assert box and all(abs(box[axis] - 29) < 0.02 for axis in ("width", "height")), box
    # Inspect the displayed asset, including fully transparent and opaque pixels.
    logo_color = logo.evaluate("""async el => {
        await el.decode();
        const canvas = document.createElement('canvas');
        canvas.width = el.naturalWidth;
        canvas.height = el.naturalHeight;
        const ctx = canvas.getContext('2d');
        ctx.drawImage(el, 0, 0);
        const pixels = ctx.getImageData(0, 0, canvas.width, canvas.height).data;
        const opaque = pixels.findIndex((v, i) => i % 4 === 3 && v === 255);
        if (opaque < 0 || !pixels.some((v, i) => i % 4 === 3 && v === 0)) return null;
        return [...pixels.slice(opaque - 3, opaque)];
    }""")
    assert logo_color == list(ImageColor.getrgb(accent)), logo_color


def select_native_theme(page, chooser, scheme):
    # Win32 exposes caption colors as write-only attributes. Capture the acknowledgement
    # of the live native command when the user explicitly changes the window theme.
    with page.expect_response(lambda response: response.url.endswith("/set_window_appearance")
                              and response.request.post_data_json["theme"] == scheme) as received:
        chooser.select_option(scheme)
    response = received.value
    assert response.headers.get("tauri-response") == "ok"
    expected = ("#202023", "#F8F8FA") if scheme == "dark" else ("#FFFFFF", "#202027")
    colors = response.request.post_data_json
    assert [colors["background"], colors["text"]] == [list(ImageColor.getrgb(value)) for value in expected]


def exercise(page, root, check_columns, screenshot=None):
    chooser = page.locator("#appearance")
    expect(chooser).to_have_value("system")
    for scheme in ("dark", "light"):
        page.emulate_media(color_scheme=scheme)
        check_appearance(page, dark=scheme == "dark")

    select_native_theme(page, chooser, "light")
    page.emulate_media(color_scheme="dark")
    check_appearance(page, dark=False)
    assert page.evaluate("localStorage.getItem('compression-tool.appearance')") == "light"
    select_native_theme(page, chooser, "dark")
    page.emulate_media(color_scheme="light")
    page.reload()
    expect(chooser).to_have_value("dark")
    check_appearance(page, dark=True)
    assert page.evaluate("localStorage.getItem('compression-tool.appearance')") == "dark"

    root.mkdir()
    for name, color in (("Stream-Start", "teal"), ("Pause", "navy"), ("Abspann", "purple")):
        Image.new("RGB", (192, 108), color).save(root / (name + ".png"))
    page.locator("#source").fill(str(root))
    expect(page.locator("#source-rows tr")).to_have_count(3)
    page.locator("#recipe").select_option("webp")
    page.locator("#preview").click()
    expect(page.locator("#rows .dest")).to_have_count(3)
    expect(page.locator("#run")).to_be_enabled()
    for scheme in ("light", "dark"):
        dark = scheme == "dark"
        chooser.select_option(scheme)
        surface = rgb("#202023" if dark else "#FFFFFF")
        accent = rgb("#C0ADFF" if dark else "#5940B4")
        for name in ("Video", "Audio", "Metadaten", "Bilder"):
            tab = page.get_by_role("tab", name=name)
            tab.click()
            expect(tab).to_have_attribute("aria-selected", "true")
            expect(tab).to_have_css("background-color", rgb("#30283E" if dark else "#EEE9FE"))
            expect(tab).to_have_css("color", accent)
            panel = page.get_by_role("tabpanel", name=name)
            check_columns(panel)
            if name == "Metadaten":
                files = panel.locator("#metadata-sources button")
                expect(files).to_have_count(3)
                current = panel.locator('#metadata-sources button[aria-current="true"]')
                expect(current).to_have_css("background-color", rgb("#30283E" if dark else "#EEE9FE"))
                readable_surface(current.locator("strong"), dark)
                expect(panel.locator('[data-field="PNG/Title"]')).to_be_visible()
            result_area = panel.locator('[data-column="results"] .result-body, [data-column="results"] .media-card-body')
            expect(result_area).to_have_css("background-color", rgb("#131316" if dark else "#ECECF1"))
            for column in ("sources", "settings", "results"):
                card = panel.locator(f'[data-column="{column}"]')
                expect(card).to_have_css("background-color", surface)
                readable_surface(card.get_by_role("heading", level=2).first, dark)
        expect(page.locator("#source-rows tr").first).to_have_css("background-color",
                                                                 rgb("#30283E" if dark else "#EEE9FE"))
        page.keyboard.press("Home")
        expect(tab).to_be_focused()
        expect(tab).to_have_css("outline-style", "solid")
        expect(tab).to_have_css("outline-color", accent)
        action = page.get_by_role("button", name="Export starten", exact=True)
        expect(action).to_have_css("background-color", accent)
        expect(action).to_have_css("color", rgb("#1D142E" if dark else "#FFFFFF"))
        page.locator('button[data-help="recipe"]').click()
        expect(page.locator(".help-popover:popover-open")).to_have_css("background-color", surface)
        page.keyboard.press("Escape")
        page.locator("#rows .trial-open").first.click()
        expect(page.locator("#compare-images")).to_be_visible(timeout=30000)
        dialog = page.get_by_role("dialog", name="Bildvorschau")
        expect(dialog).to_have_css("background-color", surface)
        expect(dialog.locator("#compare-images")).to_have_css("background-color", rgb("#131316" if dark else "#ECECF1"))
        difference = dialog.locator("#compare-difference span")
        expect(difference).to_contain_text("Ersparnis", timeout=30000)
        expect(difference).to_have_css("color", rgb("#9DE0B5" if dark else "#365D46"))
        if dark:
            backdrop = dialog.locator(".compare-viewport").first
            for style, color in (("light", "rgb(255, 255, 255)"), ("dark", "rgb(0, 0, 0)")):
                dialog.locator("#compare-background").select_option(style)
                expect(backdrop).to_have_css("background-color", color)
            dialog.locator("#compare-background").select_option("checker")
        dialog.get_by_role("button", name="Schließen").click()

    # Changing the appearance while a job is ready must preserve its source and plan.
    expect(page.locator("#recipe")).to_have_value("webp")
    expect(page.locator("#run")).to_be_enabled()
    if screenshot:
        page.locator("#tab-images").focus()
        page.screenshot(path=str(screenshot))
    page.locator("#reset").click()
    chooser.select_option("system")
    check_appearance(page, dark=False)
    assert page.evaluate("localStorage.getItem('compression-tool.appearance')") == "system"
    page.emulate_media(color_scheme="null")
