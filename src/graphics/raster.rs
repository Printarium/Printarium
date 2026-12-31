//! Static rasters. Keep straight samples in scanline order at source precision.
use crate::ir::Point;
use flate2::{Compression, write::ZlibEncoder};
use image::{ImageDecoder, codecs::jpeg::JpegDecoder, metadata::Orientation};
use lopdf::{Document, Object, ObjectId, Stream, dictionary};
use moxcms::{ColorProfile, DataColorSpace};
use sha2::{Digest, Sha256};
use std::io::{Cursor, Write};

mod headers;
#[cfg(test)]
mod tests;

const MAX_FILE: usize = 128 * 1024 * 1024;
const MAX_DECODED: usize = 256 * 1024 * 1024;

#[derive(Debug)]
pub struct Raster {
    pub size: Point,
    pub pixels: (u32, u32),
    pub source_digest: [u8; 32],
    /// Original profile, or equivalent source ICC for explicitly tagged PNG sRGB.
    pub icc: Option<Vec<u8>>,
    pub srgb: bool,
    clean_png: Option<Vec<u8>>,
    intent: Option<png::SrgbRenderingIntent>,
    gamma: Option<png::ScaledFloat>,
    chromaticities: Option<png::SourceChromaticities>,
    channels: usize,
    depth: usize,
    samples: Vec<u8>,
    alpha: Option<Vec<u8>>,
}

pub fn parse(bytes: &[u8], size: Option<Point>) -> Result<Raster, String> {
    let size = size
        .filter(|&(x, y)| x > 0 && y > 0)
        .ok_or("art.raster requires explicit positive physical dimensions")?;
    if bytes.len() > MAX_FILE {
        return Err("raster file exceeds 128 MiB".into());
    }
    let mut raster = Raster {
        size,
        pixels: (0, 0),
        source_digest: Sha256::digest(bytes).into(),
        icc: None,
        srgb: false,
        clean_png: None,
        intent: None,
        gamma: None,
        chromaticities: None,
        channels: 0,
        depth: 8,
        samples: Vec::new(),
        alpha: None,
    };
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        raster.png(bytes)?;
    } else if bytes.starts_with(b"\xff\xd8") {
        raster.jpeg(bytes)?;
    } else {
        return Err("art.raster accepts still PNG or JPEG images only".into());
    }
    if let Some(icc) = &raster.icc {
        if !crate::icc::has_header(icc) {
            return Err("invalid raster ICC profile or profile exceeds 8 MiB".into());
        }
        let profile = ColorProfile::new_from_slice(icc)
            .map_err(|e| format!("invalid raster ICC profile: {e}"))?;
        if !matches!(
            (profile.color_space, raster.channels),
            (DataColorSpace::Rgb, 3) | (DataColorSpace::Gray, 1)
        ) {
            return Err("ICC profile does not match the image color channels".into());
        }
    }
    Ok(raster)
}

fn check_size((w, h): (u32, u32), stride: usize) -> Result<usize, String> {
    let count = u64::from(w) * u64::from(h);
    if w == 0
        || h == 0
        || w > 32768
        || h > 32768
        || count > 40_000_000
        || count * stride as u64 > MAX_DECODED as u64
    {
        return Err("invalid raster dimensions (1 to 32768 pixels per side, up to 40 MP and 256 MiB decoded)".into());
    }
    Ok(count as usize * stride)
}

impl Raster {
    fn png(&mut self, bytes: &[u8]) -> Result<(), String> {
        let (tag, clean) = headers::png(bytes)?;
        let mut options = png::DecodeOptions::default();
        options.set_ignore_adler32(false);
        options.set_skip_ancillary_crc_failures(false);
        options.set_ignore_text_chunk(true);
        let mut decoder = png::Decoder::new_with_options(Cursor::new(bytes), options);
        decoder.set_limits(png::Limits {
            bytes: 32 * 1024 * 1024,
        });
        decoder.set_transformations(png::Transformations::EXPAND);
        let mut reader = decoder
            .read_info()
            .map_err(|e| format!("invalid PNG header: {e}"))?;
        let (color, depth) = reader.output_color_type();
        self.pixels = reader.info().size();
        self.depth = depth as usize;
        self.channels = match color {
            png::ColorType::Grayscale | png::ColorType::GrayscaleAlpha => 1,
            png::ColorType::Rgb | png::ColorType::Rgba => 3,
            _ => return Err("expected a grayscale or RGB PNG".into()),
        };
        let unit = self.depth / 8;
        let stride = unit * color.samples();
        let len = check_size(self.pixels, stride)?;
        let mut data = vec![0; len];
        reader
            .next_frame(&mut data)
            .map_err(|e| format!("could not decode PNG pixels: {e}"))?;
        reader
            .finish()
            .map_err(|e| format!("invalid PNG ending: {e}"))?;
        let info = reader.info();
        self.intent = info.srgb;
        self.srgb = info.srgb.is_some();
        self.gamma = info.gama_chunk;
        self.chromaticities = info.chrm_chunk;
        self.icc = match tag {
            Some(b"iCCP") => Some(
                info.icc_profile
                    .as_deref()
                    .ok_or("corrupt PNG ICC profile")?
                    .to_vec(),
            ),
            Some(b"sRGB") if self.srgb => {
                self.clean_png = Some(clean);
                Some(
                    super::srgb_profile(self.channels == 1)
                        .map_err(|e| format!("PNG sRGB ICC profile: {e}"))?,
                )
            }
            None => None,
            _ => return Err("invalid PNG sRGB tag".into()),
        };
        if color.samples() == self.channels {
            self.samples = data;
        } else {
            // Split in place; alpha is never flattened or premultiplied.
            let colors = unit * self.channels;
            let count = len / stride;
            let mut alpha = Vec::with_capacity(count * unit);
            for i in 0..count {
                let start = i * stride;
                alpha.extend_from_slice(&data[start + colors..start + stride]);
                data.copy_within(start..start + colors, i * colors);
            }
            data.truncate(count * colors);
            self.samples = data;
            self.alpha = Some(alpha);
        }
        Ok(())
    }

    fn jpeg(&mut self, bytes: &[u8]) -> Result<(), String> {
        self.icc = headers::jpeg(bytes)?;
        let decoder = JpegDecoder::new(Cursor::new(bytes))
            .map_err(|e| format!("invalid JPEG header: {e}"))?;
        self.pixels = decoder.dimensions();
        self.channels = match decoder.color_type() {
            image::ColorType::L8 => 1,
            image::ColorType::Rgb8 => 3,
            _ => return Err("expected a grayscale or RGB JPEG".into()),
        };
        self.samples = vec![0; check_size(self.pixels, self.channels)?];
        decoder
            .read_image(&mut self.samples)
            .map_err(|e| format!("could not decode JPEG pixels: {e}"))
    }

    pub fn untagged(&self) -> bool {
        self.icc.is_none()
    }

    /// The SVG backend accepts explicit sRGB only. Preserve original sample
    /// packing, palette, transparency and rendering intent without metadata.
    pub fn srgb_png(&self) -> Result<Vec<u8>, String> {
        self.clean_png
            .clone()
            .ok_or_else(|| "SVG export requires a PNG with an explicit sRGB chunk".into())
    }

    /// Upper-left first, unassociated alpha, no color conversion.
    #[cfg(test)]
    pub(crate) fn rgba8(&self) -> Vec<u8> {
        let unit = self.depth / 8;
        let sample = |v: &[u8]| {
            if unit == 1 {
                v[0]
            } else {
                ((u32::from(u16::from_be_bytes([v[0], v[1]])) + 128) / 257) as u8
            }
        };
        let mut out = Vec::with_capacity(self.samples.len() / (unit * self.channels) * 4);
        for (i, pixel) in self.samples.chunks_exact(unit * self.channels).enumerate() {
            if self.channels == 1 {
                out.extend_from_slice(&[sample(pixel); 3])
            } else {
                out.extend(pixel.chunks_exact(unit).map(sample))
            }
            out.push(self.alpha.as_ref().map_or(255, |a| sample(&a[i * unit..])))
        }
        out
    }

    pub fn ink_bounds(&self) -> Option<(Point, Point)> {
        let Some(alpha) = &self.alpha else {
            return Some(((0, 0), self.size));
        };
        let (w, h) = (self.pixels.0 as usize, self.pixels.1 as usize);
        let (mut left, mut top, mut right, mut bottom) = (w, h, 0, 0);
        for (i, a) in alpha.chunks_exact(self.depth / 8).enumerate() {
            if a.iter().any(|&x| x != 0) {
                let (x, y) = (i % w, i / w);
                left = left.min(x);
                right = right.max(x + 1);
                top = top.min(y);
                bottom = bottom.max(y + 1);
            }
        }
        if right == 0 {
            return None;
        }
        let floor =
            |i: usize, n: usize, size: i64| (i as i128 * i128::from(size) / n as i128) as i64;
        let (x, y) = self.size;
        Some((
            (floor(left, w, x), floor(h - bottom, h, y)),
            (x - floor(w - right, w, x), y - floor(top, h, y)),
        ))
    }

    fn image(&self, data: &[u8], space: Object) -> Result<Stream, String> {
        let mut encoder = ZlibEncoder::new(Vec::new(), Compression::fast());
        encoder.write_all(data).map_err(|e| e.to_string())?;
        Ok(Stream::new(
            dictionary! {
                "Type"=>"XObject","Subtype"=>"Image","Width"=>i64::from(self.pixels.0),
                "Height"=>i64::from(self.pixels.1),"BitsPerComponent"=>self.depth as i64,
                "ColorSpace"=>space,"Filter"=>"FlateDecode",
            },
            encoder.finish().map_err(|e| e.to_string())?,
        ))
    }

    pub fn embed(&self, dst: &mut Document) -> Result<ObjectId, String> {
        if dst.max_id > u32::MAX - 4 {
            return Err("PDF object number out of range".into());
        }
        let device = if self.channels == 1 {
            "DeviceGray"
        } else {
            "DeviceRGB"
        };
        let space = if let Some(bytes) = &self.icc {
            let id = dst.add_object(Stream::new(
                dictionary! {"N"=>self.channels as i64,"Alternate"=>device},
                bytes.clone(),
            ));
            Object::Array(vec!["ICCBased".into(), id.into()])
        } else {
            device.into()
        };
        let mut image = self.image(&self.samples, space)?;
        if let Some(alpha) = &self.alpha {
            let id = dst.add_object(self.image(alpha, "DeviceGray".into())?);
            image.dict.set("SMask", id);
        }
        if let Some(intent) = self.intent {
            let name = match intent {
                png::SrgbRenderingIntent::Perceptual => "Perceptual",
                png::SrgbRenderingIntent::RelativeColorimetric => "RelativeColorimetric",
                png::SrgbRenderingIntent::AbsoluteColorimetric => "AbsoluteColorimetric",
                png::SrgbRenderingIntent::Saturation => "Saturation",
            };
            image.dict.set("Intent", name);
        }
        // Partial PNG color evidence does not justify assigning a device profile.
        if let Some(gamma) = self.gamma {
            image.dict.set("PFGamma", i64::from(gamma.into_scaled()))
        }
        if let Some(c) = self.chromaticities {
            let values = [c.white, c.red, c.green, c.blue]
                .into_iter()
                .flat_map(|(x, y)| [x, y])
                .map(|v| Object::Integer(i64::from(v.into_scaled())))
                .collect();
            image.dict.set("PFChromaticities", Object::Array(values));
        }
        let id = dst.add_object(image);
        let (w, h) = super::mm(self.size);
        let contents = format!("q\n{w:.6} 0 0 {h:.6} 0 0 cm\n/Im Do\nQ\n");
        Ok(dst.add_object(Stream::new(
            dictionary! {
                "Type"=>"XObject","Subtype"=>"Form","FormType"=>1,
                "BBox"=>vec![0.into(),0.into(),w.into(),h.into()],
                "Resources"=>dictionary!{"XObject"=>dictionary!{"Im"=>id}},
            },
            contents.into_bytes(),
        )))
    }
}
