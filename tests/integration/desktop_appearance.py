"""Verify the appearance preference, active jobs and output preview in the real WebView."""
from PIL import Image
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


def exercise(page, root, check_columns, screenshot=None):
    chooser = page.locator("#appearance")
    document = page.locator("html")
    expect(chooser).to_have_value("system")
    for scheme in ("dark", "light"):
        page.emulate_media(color_scheme=scheme)
        expect(document).to_have_css("color-scheme", scheme)
        readable_surface(page.locator(".appbar"), dark=scheme == "dark")

    chooser.select_option("light")
    page.emulate_media(color_scheme="dark")
    expect(document).to_have_css("color-scheme", "light")
    readable_surface(chooser, dark=False)
    chooser.select_option("dark")
    page.emulate_media(color_scheme="light")
    page.reload()
    expect(chooser).to_have_value("dark")
    expect(document).to_have_css("color-scheme", "dark")
    readable_surface(chooser, dark=True)

    root.mkdir()
    for name, color in (("Stream-Start", "teal"), ("Pause", "navy"), ("Abspann", "purple")):
        Image.new("RGB", (192, 108), color).save(root / (name + ".png"))
    page.locator("#source").fill(str(root))
    expect(page.locator("#source-rows tr")).to_have_count(3)
    page.locator("#recipe").select_option("webp")
    page.locator("#preview").click()
    expect(page.locator("#rows .dest")).to_have_count(3)
    expect(page.locator("#run")).to_be_enabled()
    for kind in ("video", "audio", "images"):
        tab = page.locator("#tab-" + kind)
        tab.click()
        panel = page.locator("#panel-" + kind)
        if kind == "audio":
            chooser.select_option("light")
            expect(tab).to_have_attribute("aria-selected", "true")
            readable_surface(panel.locator("#audio-title"), dark=False)
            chooser.select_option("dark")
            expect(tab).to_have_attribute("aria-selected", "true")
        check_columns(panel)
        for column in ("sources", "settings", "results"):
            readable_surface(panel.locator(f'[data-column="{column}"] h2').first, dark=True)
    readable_surface(page.locator("#recipe"), dark=True)
    page.locator('button[data-help="recipe"]').click()
    readable_surface(page.locator(".help-popover:popover-open"), dark=True)
    page.keyboard.press("Escape")

    # Changing the appearance while a job is ready must preserve its source and plan.
    chooser.select_option("light")
    expect(page.locator("#recipe")).to_have_value("webp")
    expect(page.locator("#run")).to_be_enabled()
    chooser.select_option("dark")
    page.locator("#rows .trial-open").first.click()
    expect(page.locator("#compare-images")).to_be_visible(timeout=30000)
    readable_surface(page.locator("#image-comparison"), dark=True)
    backdrop = page.locator("#compare-images .compare-viewport").first
    for style, color in (("light", "rgb(255, 255, 255)"), ("dark", "rgb(0, 0, 0)")):
        page.locator("#compare-background").select_option(style)
        expect(backdrop).to_have_css("background-color", color)
    page.locator("#compare-background").select_option("checker")
    page.locator("#compare-close").click()
    if screenshot:
        page.locator("#tab-images").focus()
        page.screenshot(path=str(screenshot))
    page.locator("#reset").click()
    chooser.select_option("system")
    expect(document).to_have_css("color-scheme", "light")
    page.emulate_media(color_scheme="null")
