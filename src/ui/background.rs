use super::*;
use ::image::{ImageFormat, ImageReader, imageops::FilterType};
use std::path::PathBuf;

#[derive(Default, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(super) enum Style {
    #[default]
    Clear,
    Mist,
    Blue,
    Mint,
    Night,
    Image(PathBuf),
}

#[derive(Default)]
pub(super) struct Background {
    style: Style,
    saved: Style,
    layer: Option<native::Backdrop>,
    requested: Option<(u32, u32)>,
    seq: u64,
}

fn render(style: Style, (w, h): (u32, u32)) -> Result<(Vec<u8>, u8), String> {
    if w == 0 || h == 0 || w as u64 * h as u64 > 40_000_000 {
        return Err("当前屏幕尺寸不支持此背景".into());
    }
    let (from, to, alpha) = match style {
        Style::Clear => return Err("背景为空".into()),
        Style::Mist => ([240, 246, 255], [255, 255, 255], 112),
        Style::Blue => ([148, 194, 255], [200, 188, 255], 118),
        Style::Mint => ([134, 236, 203], [191, 223, 255], 115),
        Style::Night => ([18, 29, 58], [30, 50, 78], 160),
        Style::Image(path) => {
            // Only explicitly chosen local files. Do not fetch remote paths
            // while reloading preferences at startup.
            if !matches!(path.components().next(),Some(std::path::Component::Prefix(p)) if matches!(p.kind(),std::path::Prefix::Disk(_)|std::path::Prefix::VerbatimDisk(_)))
                || !path.is_absolute()
            {
                return Err("请选择本地磁盘上的图片".into());
            }
            let bad = "无法读取背景图片，请重新选择本机 PNG、JPG、WebP 或 BMP";
            let input = std::fs::File::open(&path).map_err(|_| bad)?;
            let metadata = input.metadata().map_err(|_| bad)?;
            if !metadata.is_file() {
                return Err(bad.into());
            }
            if metadata.len() > 32 * 1024 * 1024 {
                return Err("请使用 32 MB 以内的图片".into());
            }
            let mut reader = ImageReader::new(std::io::BufReader::new(input))
                .with_guessed_format()
                .map_err(|_| bad)?;
            if !matches!(
                reader.format(),
                Some(ImageFormat::Png | ImageFormat::Jpeg | ImageFormat::WebP | ImageFormat::Bmp)
            ) {
                return Err(bad.into());
            }
            let mut limits = ::image::Limits::default();
            limits.max_image_width = Some(12288);
            limits.max_image_height = Some(12288);
            limits.max_alloc = Some(192 * 1024 * 1024);
            reader.limits(limits);
            let image = reader.decode().map_err(|_| bad)?;
            // Crop before resizing so a panoramic file cannot cause an
            // enormous temporary allocation in resize_to_fill.
            let (iw, ih) = (image.width(), image.height());
            if iw == 0 || ih == 0 {
                return Err(bad.into());
            }
            let cw = iw.min((ih as u64 * w as u64 / h as u64) as u32).max(1);
            let ch = ih.min((iw as u64 * h as u64 / w as u64) as u32).max(1);
            let mut bytes = image
                .crop_imm((iw - cw) / 2, (ih - ch) / 2, cw, ch)
                .resize_exact(w, h, FilterType::Triangle)
                .into_rgba8()
                .into_raw();
            for px in bytes.as_chunks_mut::<4>().0 {
                px.swap(0, 2);
                let alpha = px[3] as u16;
                if alpha != 255 {
                    px[3] = 255;
                    for channel in &mut px[..3] {
                        *channel = ((*channel as u16 * alpha + 245 * (255 - alpha)) / 255) as u8;
                    }
                }
            }
            return Ok((bytes, 156));
        }
    };
    let mut bytes = Vec::with_capacity((w * h * 4) as usize);
    for y in 0..h {
        let channel = |i: usize| ((from[i] * (h - y) + to[i] * y) / h) as u8;
        let pixel = [channel(2), channel(1), channel(0), 255];
        for _ in 0..w {
            bytes.extend_from_slice(&pixel);
        }
    }
    Ok((bytes, alpha))
}

impl View {
    pub(in crate::ui) fn background_button(
        &self,
        button: Stateful<Div>,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let drop_target = button
            .drag_over::<ExternalPaths>(|style, _, _, _| style.bg(rgb(0xc9dcff)))
            .on_drop(cx.listener(|view, files: &ExternalPaths, win, cx| {
                cx.stop_propagation();
                if let [path] = files.paths() {
                    view.choose_background(Style::Image(path.clone()), win, cx);
                } else {
                    view.toast("请一次拖入一张本机图片", false, win, cx);
                }
                cx.notify();
            }));
        self.command(
            self.hint(drop_target, "选择背景或拖一张图片到这里 · Ctrl + Shift + G"),
            Cmd::Background,
            cx,
        )
    }

    pub(super) fn background_menu(&self, items: &mut MenuItems) {
        let current = &self.background.style;
        items.push((
            "添加本地图片…".into(),
            "image-plus".into(),
            Cmd::ChooseImage,
            matches!(current, Style::Image(_)),
        ));
        for (style, label, glyph) in [
            (Style::Clear, "透明 · 移除背景", "image-off"),
            (Style::Mist, "云白", "cloud"),
            (Style::Blue, "浅蓝渐变", "palette"),
            (Style::Mint, "薄荷渐变", "leaf"),
            (Style::Night, "夜色", "moon"),
        ] {
            let on = &style == current;
            items.push((label.into(), glyph.into(), Cmd::SetBackground(style), on));
        }
    }

    pub(super) fn choose_image(&mut self, win: &Window, cx: &mut Context<Self>) {
        let selection = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("选择背景图片".into()),
        });
        cx.spawn_in(win, async move |view, cx| {
            let Ok(result) = selection.await else { return };
            let _ = view.update_in(cx, |view, win, cx| {
                match result {
                    Ok(Some(mut files)) if !files.is_empty() => {
                        view.choose_background(Style::Image(files.remove(0)), win, cx)
                    }
                    Err(_) => view.toast("无法打开图片选择器", false, win, cx),
                    _ => (),
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn load_background(&mut self, win: &Window, cx: &mut Context<Self>) {
        if self.engine.owner == Owner::Mcp {
            return;
        }
        let Some(store) = &self.history.store else {
            return;
        };
        let result = store.preference("background");
        cx.spawn_in(win, async move |view, cx| {
            if let Ok(Some(raw)) = result.recv().await
                && let Ok(style) = serde_json::from_str::<Style>(&raw)
            {
                let _ = view.update(cx, |view, cx| {
                    if view.background.seq == 0 {
                        view.background.style = style;
                        cx.notify();
                    }
                });
            }
        })
        .detach();
    }

    fn persist_background(&self) {
        if self.engine.owner != Owner::Mcp
            && let Some(store) = &self.history.store
            && let Ok(json) = serde_json::to_string(&self.background.style)
        {
            store.set_preference("background", json);
        }
    }

    pub(super) fn choose_background(&mut self, style: Style, win: &Window, cx: &mut Context<Self>) {
        self.background.seq += 1;
        self.background.requested = None;
        self.background.style = style;
        if self.background.style == Style::Clear {
            self.background.layer = None;
            self.background.saved = Style::Clear;
            self.persist_background();
        }
        self.fit_background(win, cx);
    }

    pub(super) fn fit_background(&mut self, win: &Window, cx: &mut Context<Self>) {
        if self.background.style == Style::Clear {
            return;
        }
        if self.shell.desktop.is_none() || self.desktop.collapsed {
            if self.background.requested.take().is_some() {
                self.background.seq += 1;
            }
            self.background.layer = None;
            return;
        }
        let Some(size) = self.shell.background_size() else {
            return;
        };
        if self.background.requested == Some(size) {
            return;
        }
        self.background.requested = Some(size);
        self.background.seq += 1;
        let seq = self.background.seq;
        let style = self.background.style.clone();
        cx.spawn_in(win, async move |view, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { render(style, size) })
                .await;
            let _ = view.update_in(cx, |view, win, cx| {
                if seq != view.background.seq {
                    return;
                }
                let painted = result.and_then(|(pixels, alpha)| {
                    if view.background.layer.is_none() {
                        view.background.layer = view.shell.create_background();
                    }
                    if view
                        .background
                        .layer
                        .as_ref()
                        .is_some_and(|layer| layer.paint(size, &pixels, alpha))
                    {
                        Ok(())
                    } else {
                        Err("无法显示背景，请检查显示设置".to_owned())
                    }
                });
                if let Err(message) = painted {
                    view.background.style = view.background.saved.clone();
                    if view.background.style == Style::Clear {
                        view.background.layer = None;
                    }
                    view.toast(message, false, win, cx);
                } else {
                    view.background.saved = view.background.style.clone();
                }
                view.persist_background();
                cx.notify();
            });
        })
        .detach();
    }
}

#[cfg(test)]
mod tests {
    use super::{Style, render};
    use ::image::{Rgb, RgbImage, Rgba, RgbaImage};
    use tempfile::tempdir;

    #[test]
    fn all_background_presets_use_bgra_and_a_bounded_constant_alpha() {
        for style in [Style::Mist, Style::Blue, Style::Mint, Style::Night] {
            let (pixels, alpha) = render(style, (12, 10)).unwrap();
            assert_eq!(pixels.len(), 480);
            assert!((1..255).contains(&alpha));
            assert_ne!(pixels[0..3], pixels[476..479]);
            assert!(pixels.as_chunks::<4>().0.iter().all(|p| p[3] == 255));
        }
        assert!(render(Style::Clear, (10, 10)).is_err());
        assert!(render(Style::Blue, (0, 10)).is_err());
        assert!(render(Style::Mint, (u32::MAX, u32::MAX)).is_err());
    }

    #[test]
    fn local_images_are_center_cropped_and_transparency_is_flattened() {
        let folder = tempdir().unwrap();
        let path = folder.path().join("我的 背景.png");
        let mut input = RgbaImage::from_pixel(6, 2, Rgba([0, 255, 0, 255]));
        for y in 0..2 {
            input.put_pixel(2, y, Rgba([10, 50, 180, 255]));
            input.put_pixel(3, y, Rgba([0, 0, 0, 0]));
        }
        input.save(&path).unwrap();
        let (pixels, alpha) = render(Style::Image(path), (2, 2)).unwrap();
        assert_eq!(alpha, 156);
        assert_eq!(pixels[0..8], [180, 50, 10, 255, 245, 245, 245, 255]);
        for suffix in ["jpg", "webp", "bmp"] {
            let path = folder.path().join(format!("sample.{suffix}"));
            RgbImage::from_pixel(24, 12, Rgb([18, 88, 135]))
                .save(&path)
                .unwrap();
            assert_eq!(
                render(Style::Image(path), (18, 20)).unwrap().0.len(),
                18 * 20 * 4
            );
        }
    }

    #[test]
    fn invalid_nonlocal_and_oversized_background_inputs_fail_before_display() {
        let folder = tempdir().unwrap();
        let path = folder.path().join("invalid.png");
        std::fs::write(&path, b"not an image").unwrap();
        assert!(render(Style::Image(path.clone()), (2, 2)).is_err());
        std::fs::File::create(&path)
            .unwrap()
            .set_len(32 * 1024 * 1024 + 1)
            .unwrap();
        assert!(
            render(Style::Image(path), (2, 2))
                .unwrap_err()
                .contains("32 MB")
        );
        for path in ["relative.png", r"\\example.invalid\share\image.jpg"] {
            assert!(
                render(Style::Image(path.into()), (100, 100))
                    .unwrap_err()
                    .contains("本地磁盘")
            );
        }
    }
}
