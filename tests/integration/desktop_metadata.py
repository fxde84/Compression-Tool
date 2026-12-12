"""Use real Windows drops and read the exported tags independently."""
import json
import shutil
import subprocess
import zipfile
import xml.etree.ElementTree as ET

from PIL import Image, PngImagePlugin
from playwright.sync_api import expect

from audio_cli import recording, decode
from video_cli import FIXTURE


def probe(path):
    return json.loads(subprocess.check_output([
        "ffprobe", "-v", "error", "-show_format", "-show_streams", "-of", "json", path,
    ]))


def exercise(page, process, root, native_files, check_columns, screenshot=None):
    root.mkdir()

    def drop(*files):
        native_files("windows_drop.ps1", process.pid, *files)

    def field(name):
        return page.locator(f'#metadata-fields [data-field="{name}"]')

    def export(path):
        expect(page.locator("#metadata-destination")).to_have_value(str(path))
        page.locator("#metadata-export").click()
        expect(page.locator("#metadata-status")).to_contain_text("Kopie gespeichert", timeout=15000)
        expect(page.locator("#metadata-status")).to_have_attribute("data-state", "success")
        assert path.is_file()

    wav = root / "Interview.wav"
    pcm = recording(wav, seconds=1)
    photo = root / "Interview.png"
    info = PngImagePlugin.PngInfo()
    info.add_text("Title", "Interview")
    info.add_itxt("ArtistNote", "Notiz")
    info.add_itxt("XML:com.adobe.xmp", (
        '<x:xmpmeta xmlns:x="adobe:ns:meta/"><rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#">'
        '<rdf:Description xmlns:dc="http://purl.org/dc/elements/1.1/" xmlns:xmp="http://ns.adobe.com/xap/1.0/" '
        'xmp:Label="Grün"><dc:title><rdf:Alt><rdf:li xml:lang="x-default">Alt</rdf:li>'
        '</rdf:Alt></dc:title></rdf:Description></rdf:RDF></x:xmpmeta>'
    ))
    Image.new("RGB", (37, 29), "#604080").save(photo, pnginfo=info)
    original = photo.read_bytes()
    video = root / "Interview.mp4"
    shutil.copyfile(FIXTURE, video)
    origin = page.locator("#metadata-origin")
    rows = page.locator("#metadata-sources button")
    page.locator("#tab-metadata").click()
    expect(page.locator("#metadata-empty")).to_be_visible()
    check_columns(page.locator("#panel-metadata"), sources=["#metadata-sources"],
                  settings=["#metadata-fields"], results=["#metadata-preview", "#metadata-export"])
    page.locator("#tab-audio").click()
    drop(wav)
    expect(page.locator("#audio-rows")).to_contain_text(wav.name)
    page.locator("#audio-profile").select_option("mp3")
    page.locator("#audio-bitrate").select_option("96")
    expect(page.locator("#audio-action")).to_have_text("Export prüfen")
    page.locator("#audio-metadata").click()
    expect(origin).to_have_value("audio")
    field("Format/title").fill("Interview · Grüße")
    expect(page.locator("#metadata-preview")).to_contain_text("Interview · Grüße")
    page.locator("#tab-images").click()
    drop(photo)
    expect(page.locator("#selected-files")).to_have_text("1 Bild ausgewählt")
    page.locator("#recipe").select_option("original")
    page.locator("#preview").click()
    expect(page.locator("#run")).to_be_enabled()
    page.locator("#images-metadata").click()
    expect(origin).to_have_value("images")
    expect(field("PNG/Title")).to_have_value("Interview")
    field("PNG/Title").fill("Bild & Ton")
    field("PNG/ArtistNote").fill("")
    field("XMP/title").fill("Grüße <Bild> & Ton")
    field("XMP/Label").fill('Blau "und" Grün')
    changes = page.locator("#metadata-preview .metadata-change")
    expect(changes.locator("small")).to_contain_text(["PNG · Title", "PNG · ArtistNote", "XMP · Label", "XMP · title"])
    expect(changes.locator(".metadata-remove-value")).to_have_text("Entfernen")
    page.locator("#metadata-filter").fill("XMP")
    expect(field("PNG/Title")).to_be_hidden()
    expect(field("XMP/title")).to_be_visible()
    page.locator("#metadata-filter").fill("")
    page.locator("#tab-video").click()
    drop(video)
    expect(page.locator("#video-name")).to_contain_text(video.name)
    page.locator("#video-metadata").click()
    expect(origin).to_have_value("video")
    field("Format/title").fill("Video 1")
    page.locator("#tab-metadata").click()
    expect(origin).to_have_value("all")
    expect(rows).to_have_count(3)
    current = page.locator('#metadata-sources button[aria-current="true"]')
    current.focus()
    page.keyboard.press("Home")
    expect(rows.first).to_be_focused()
    expect(rows.first).to_have_css("outline-style", "solid")
    page.keyboard.press("ArrowDown")
    expect(rows.nth(1)).to_be_focused()
    page.keyboard.press("End")
    expect(rows.last).to_be_focused()
    page.keyboard.press("ArrowUp")
    expect(rows.nth(1)).to_be_focused()
    rows.filter(has_text=photo.name).click()
    expect(field("PNG/Title")).to_have_value("Bild & Ton")
    if screenshot:
        page.screenshot(path=str(screenshot))
    page.locator("#language").select_option("en")
    expect(page.locator("#tab-metadata")).to_have_text("Metadata")
    expect(field("PNG/Title")).to_have_value("Bild & Ton")
    page.locator("#language").select_option("de")
    copy = root / "Interview-meta.png"
    export(copy)
    with Image.open(copy) as result, Image.open(photo) as source:
        assert result.tobytes() == source.tobytes()
        assert result.info["Title"] == "Bild & Ton" and "ArtistNote" not in result.info
        tree = ET.fromstring(result.info["XML:com.adobe.xmp"])
        assert tree.find(".//{*}li").text == "Grüße <Bild> & Ton"
        assert tree.find(".//{*}Description").get("{http://ns.adobe.com/xap/1.0/}Label") == 'Blau "und" Grün'
    assert photo.read_bytes() == original
    field("PNG/Title").fill("Belegtes Ziel")
    page.locator("#metadata-export").click()
    expect(page.locator("#metadata-status")).to_contain_text("belegt")
    expect(page.locator("#metadata-status")).to_have_attribute("data-state", "error")
    with Image.open(copy) as result:
        assert result.info["Title"] == "Bild & Ton"
    rows.filter(has_text=wav.name).click()
    expect(field("Format/title")).to_have_value("Interview · Grüße")
    if screenshot:
        page.screenshot(path=str(screenshot.with_stem(screenshot.stem + "-audio")))
    audio_copy = root / "Interview-meta.wav"
    export(audio_copy)
    assert probe(audio_copy)["format"]["tags"]["title"] == "Interview · Grüße"
    assert decode(audio_copy, "s24le") == pcm
    rows.filter(has_text=video.name).click()
    expect(field("Format/title")).to_have_value("Video 1")
    video_copy = root / "Interview-meta.mp4"
    export(video_copy)
    source_video, saved_video = probe(video), probe(video_copy)
    assert saved_video["format"]["tags"]["title"] == "Video 1"
    assert saved_video["format"]["tags"]["creation_time"] == source_video["format"]["tags"]["creation_time"]
    for before, after in zip(source_video["streams"], saved_video["streams"], strict=True):
        assert before["codec_name"] == after["codec_name"]
        assert before.get("tags") == after.get("tags")
    page.locator("#reset").click()
    expect(rows).to_have_count(3)
    page.locator("#tab-audio").click()
    expect(page.locator("#audio-profile")).to_have_value("mp3")
    expect(page.locator("#audio-action")).to_have_text("Export prüfen")
    expect(page.locator("#audio-bitrate")).to_have_value("96")
    page.locator("#audio-action").click()
    expect(page.locator("#audio-action")).to_have_text("Export starten")
    page.locator("#reset").click()
    page.locator("#tab-metadata").click()
    expect(rows).to_have_count(2)
    expect(origin).to_have_value("all")
    page.locator("#tab-images").click()
    expect(page.locator("#run")).to_be_enabled()
    expect(page.locator("#recipe")).to_have_value("original")
    page.locator("#reset").click()
    page.locator("#tab-video").click()
    page.locator("#reset").click()
    page.locator("#tab-metadata").click()
    expect(rows).to_have_count(0)
    expect(page.locator("#metadata-tools")).to_be_hidden()
    expect(page.locator("#metadata-export")).to_be_disabled()
    page.locator("#tab-video").click()
    drop(video)
    expect(page.locator("#video-name")).to_contain_text(video.name)
    page.locator("#tab-images").click()
    archive = root / "Bilder.zip"
    with zipfile.ZipFile(archive, "w") as z:
        z.write(photo, "a/Interview.png")
        z.write(photo, "b/Interview.png")
    drop(archive)
    expect(page.locator("#source-rows tr")).to_have_count(2)
    page.locator("#images-metadata").click()
    expect(rows).to_have_count(2)
    expect(rows.locator(".metadata-source-path")).to_contain_text(["a/", "Bilder.zip", "b/", "Bilder.zip"])
    field("PNG/Title").fill("Erste Datei")
    rows.nth(1).click()
    expect(field("PNG/Title")).to_have_value("Interview")
    rows.first.click()
    expect(field("PNG/Title")).to_have_value("Erste Datei")
    page.locator("#metadata-destination").fill(str(root / "aus-zip.png"))
    export(root / "aus-zip.png")
    page.locator("#tab-images").click()
    page.locator("#reset").click()

    # JPEG and WebP copies retain orientation and the encoded image.
    photos = [root / "Foto.jpg", root / "Foto.webp"]
    exif = Image.Exif()
    exif[274] = 6
    exif[315] = "Artist"
    for path in photos:
        Image.new("RGB", (37, 29), "#604080").save(path, exif=exif)
    drop(*photos)
    expect(page.locator("#source-rows tr")).to_have_count(2)
    page.locator("#images-metadata").click()
    for path in photos:
        rows.filter(has_text=path.name).click()
        expect(field("EXIF/Artist")).to_have_value("Artist")
        field("EXIF/XPTitle").fill("Frühling ☀")
        field("EXIF/Artist").fill("FX")
        out = path.with_stem("Foto-meta")
        export(out)
        with Image.open(out) as result, Image.open(path) as source:
            assert source.tobytes() == result.tobytes()
            assert result.getexif()[274] == 6 and result.getexif()[315] == "FX"
            assert bytes(result.getexif()[0x9c9b]).decode("utf-16le").rstrip("\0") == "Frühling ☀"

    # Replacing a file since inspection must prevent publication.
    photos[-1].write_bytes(photos[-1].read_bytes() + b"changed")
    page.locator("#metadata-destination").fill(str(root / "veraltet.webp"))
    page.locator("#metadata-export").click()
    expect(page.locator("#metadata-status")).to_contain_text("geändert")
    assert not (root / "veraltet.webp").exists()

    sounds = []
    for ext in ["flac", "mp3", "m4a", "opus", "ogg"]:
        path = root / ("Musik." + ext)
        subprocess.run(["ffmpeg", "-v", "error", "-i", wav, "-metadata", "artist=Alt",
                        "-metadata", "title=Alt", path], check=True)
        sounds.append(path)
    page.locator("#tab-audio").click()
    drop(*sounds)
    expect(page.locator("#audio-rows li")).to_have_count(len(sounds))
    page.locator("#audio-rows li").first.get_by_role("checkbox").uncheck()
    page.locator("#audio-metadata").click()
    expect(rows).to_have_count(len(sounds))
    expect(rows.first).to_contain_text("abgewählt")
    for path in sounds:
        rows.filter(has_text=path.name).click()
        prefix = "Stream 0/" if path.suffix in (".ogg", ".opus") else "Format/"
        expect(field(prefix + "title")).to_have_value("Alt")
        field(prefix + "title").fill("Neuer Titel")
        field(prefix + "artist").fill("")
        out = path.with_stem("Musik-meta")
        export(out)
        data = probe(out)
        tags = (data["streams"][0] if prefix.startswith("Stream") else data["format"])["tags"]
        tags = {key.lower(): value for key, value in tags.items()}
        assert tags["title"] == "Neuer Titel" and "artist" not in tags

    mkv = root / "Zusatz.mkv"
    subprocess.run(["ffmpeg", "-v", "error", "-i", video, "-map", "0", "-c", "copy", mkv], check=True)
    page.locator("#tab-video").click()
    drop(mkv)
    expect(page.locator("#video-batch-rows li")).to_have_count(2)
    page.locator("#video-metadata").click()
    expect(rows).to_have_count(2)
    rows.filter(has_text=mkv.name).click()
    field("Format/title").fill("Zweite Aufnahme")
    field("Stream 1/title").fill("Spielton")
    export(mkv.with_stem("Zusatz-meta"))
    print("Gemeinsame Listen, ZIP, Sprache, Entwürfe, Rezepte, Quellwechsel und Metadatenkopien für drei Bild-, sechs Audio- und zwei Videoformate erfolgreich.", flush=True)
