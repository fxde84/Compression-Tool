use crate::exif;
use anyhow::{Result, ensure};
use fast_image_resize::images::Image;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct PhotoEdit {
    /// Clockwise degrees in the displayed orientation.
    pub rotation: u16,
    pub crop: Option<CropRect>,
    pub order: EditOrder,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EditOrder {
    #[default]
    RotateThenCrop,
    CropThenRotate,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CropRect {
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
}

impl CropRect {
    fn check_bounds(self, (w, h): (u32, u32)) -> Result<()> {
        ensure!(
            self.width > 0
                && self.height > 0
                && self.x.checked_add(self.width).is_some_and(|x| x <= w)
                && self.y.checked_add(self.height).is_some_and(|y| y <= h),
            "Ausschnitt liegt außerhalb des Bildes ({w} × {h} px)"
        );
        Ok(())
    }

    fn extract(self, image: &Image<'static>) -> Result<Image<'static>> {
        self.check_bounds((image.width(), image.height()))?;
        let mut output = Image::new(self.width, self.height, image.pixel_type());
        let bytes = image.pixel_type().size();
        let stride = self.width as usize * bytes;
        let left = self.x as usize * bytes;
        for (src, dst) in image
            .buffer()
            .chunks_exact(image.width() as usize * bytes)
            .skip(self.y as usize)
            .zip(output.buffer_mut().chunks_exact_mut(stride))
        {
            dst.copy_from_slice(&src[left..left + stride]);
        }
        Ok(output)
    }
}

impl PhotoEdit {
    pub(crate) fn validate(self) -> Result<()> {
        ensure!(
            matches!(self.rotation, 0 | 90 | 180 | 270),
            "Drehung muss 0, 90, 180 oder 270 Grad betragen"
        );
        if let Some(crop) = self.crop {
            super::check_axis(crop.width)?;
            super::check_axis(crop.height)?;
        }
        Ok(())
    }

    pub(crate) fn dimensions(self, (w, h): (u32, u32)) -> Result<(u32, u32)> {
        self.validate()?;
        let rotate = |(w, h)| {
            if matches!(self.rotation, 90 | 270) {
                (h, w)
            } else {
                (w, h)
            }
        };
        let bounds = match self.order {
            EditOrder::RotateThenCrop => rotate((w, h)),
            EditOrder::CropThenRotate => (w, h),
        };
        let cropped = if let Some(rect) = self.crop {
            rect.check_bounds(bounds)?;
            (rect.width, rect.height)
        } else {
            bounds
        };
        Ok(match self.order {
            EditOrder::RotateThenCrop => cropped,
            EditOrder::CropThenRotate => rotate(cropped),
        })
    }

    pub(crate) fn apply(
        self,
        source: &Image<'static>,
        pixels: &mut Option<Image<'static>>,
    ) -> Result<()> {
        self.validate()?;
        let rotate = |pixels: &mut Option<Image<'static>>| {
            let orientation = match self.rotation {
                90 => 6,
                180 => 3,
                270 => 8,
                _ => return,
            };
            *pixels = Some(exif::orient(pixels.as_ref().unwrap_or(source), orientation));
        };
        let crop = |pixels: &mut Option<Image<'static>>| -> Result<()> {
            if let Some(rect) = self.crop {
                *pixels = Some(rect.extract(pixels.as_ref().unwrap_or(source))?);
            }
            Ok(())
        };
        match self.order {
            EditOrder::RotateThenCrop => {
                rotate(pixels);
                crop(pixels)?;
            }
            EditOrder::CropThenRotate => {
                crop(pixels)?;
                rotate(pixels);
            }
        }
        Ok(())
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.rotation == 0 && self.crop.is_none()
    }
}
