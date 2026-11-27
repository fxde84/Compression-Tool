# Fotoreferenz für die AVIF-Qualitätsmessung

`avif-astronaut.png` zeigt die Astronautin Eileen Collins. Das NASA-Foto gehört zur gemeinfreien Bildsammlung von scikit-image. Es dient als reproduzierbares RGB-Fotomotiv für Dateigröße und Farbabweichung. [Herkunft und Freigabe](https://scikit-image.org/docs/stable/api/skimage.data.html#skimage.data.astronaut) · [Originalbild aus scikit-image 0.24.0](https://raw.githubusercontent.com/scikit-image/scikit-image/v0.24.0/skimage/data/astronaut.png)

Die Originaldatei hat die SHA-256-Prüfsumme `88431cd9653ccd539741b555fb0a46b61558b301d4110412b5bc28b5e3ea6cb5`. Für die Testkopie verwendet Pillow 13.0.0 RGB und Lanczos. Der Integrationstest liest die mitgelieferte Kopie offline.

```python
from PIL import Image

with Image.open("astronaut.png") as source:
    reference = source.convert("RGB").resize((192, 192), Image.Resampling.LANCZOS)
    reference.info.clear()
    reference.save("avif-astronaut.png")
```
