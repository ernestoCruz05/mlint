use cosmic_text::{Attrs, Buffer, Color, FontSystem, Metrics, Shaping, SwashCache};
use tiny_skia::{Pixmap, PremultipliedColorU8};

struct Colors;

impl Colors {
    const BG: [u8; 4] = [0x11, 0x11, 0x11, 0xF0];
    const BORDER: [u8; 4] = [0xEE, 0x44, 0x44, 0xFF];
    const TITLE: Color = Color::rgba(0xFF, 0x66, 0x66, 0xFF);
    const SEPARATOR: [u8; 4] = [0xFF, 0xFF, 0xFF, 0x60];
    const TEXT: Color = Color::rgba(0xDD, 0xDD, 0xDD, 0xFF);
    const DIM: Color = Color::rgba(0x88, 0x88, 0x88, 0xFF);
}

const FONT_SIZE: f32 = 16.0;
const LINE_HEIGHT: f32 = 22.0;
const PAD_X: i32 = 20;
const PAD_Y: i32 = 14;
const TITLE_GAP: i32 = 12;
const BORDER_W: i32 = 3;
const MAX_VISIBLE_ERRORS: usize = 10;

pub fn render_error_banner(
    error_text: &str,
    surface_width: u32,
    font_system: &mut FontSystem,
    swash_cache: &mut SwashCache,
) -> Option<(Pixmap, u32, u32)> {
    if error_text.is_empty() || surface_width == 0 {
        return None;
    }

    let buf_w = surface_width as i32;
    let content_w = buf_w - PAD_X * 2 - BORDER_W * 2;
    if content_w <= 0 {
        return None;
    }

    let title = "CONFIG ERROR";
    let title_metrics = Metrics::new(FONT_SIZE, LINE_HEIGHT);
    let mut title_buffer = Buffer::new(font_system, title_metrics);
    title_buffer.set_size(font_system, Some(content_w as f32), None);
    title_buffer.set_text(
        font_system,
        title,
        Attrs::new().family(cosmic_text::Family::Monospace),
        Shaping::Advanced,
    );
    title_buffer.shape_until_scroll(font_system, false);

    let title_height = title_buffer
        .layout_runs()
        .map(|run| run.line_height)
        .sum::<f32>()
        .max(LINE_HEIGHT);

    let error_lines: Vec<&str> = error_text.lines().collect();
    let total_errors = error_lines.len();
    let visible_errors = total_errors.min(MAX_VISIBLE_ERRORS);
    let hidden_errors = total_errors.saturating_sub(MAX_VISIBLE_ERRORS);

    let mut visible_text = error_lines[..visible_errors].join("\n");
    if hidden_errors > 0 {
        visible_text.push_str(&format!("\n({hidden_errors} more...)"));
    }

    let text_metrics = Metrics::new(FONT_SIZE, LINE_HEIGHT);
    let mut text_buffer = Buffer::new(font_system, text_metrics);
    text_buffer.set_size(font_system, Some(content_w as f32), None);
    text_buffer.set_text(
        font_system,
        &visible_text,
        Attrs::new().family(cosmic_text::Family::Monospace),
        Shaping::Advanced,
    );
    text_buffer.shape_until_scroll(font_system, false);

    let text_height: f32 = text_buffer
        .layout_runs()
        .map(|run| run.line_height)
        .sum::<f32>()
        .max(LINE_HEIGHT);

    let buf_h =
        BORDER_W + PAD_Y + title_height as i32 + TITLE_GAP + text_height as i32 + PAD_Y + BORDER_W;

    if buf_h <= 0 {
        return None;
    }

    let mut pixmap = Pixmap::new(buf_w as u32, buf_h as u32)?;

    let [r, g, b, a] = Colors::BG;
    fill_rect(&mut pixmap, 0, 0, buf_w as u32, buf_h as u32, r, g, b, a);

    let [r, g, b, a] = Colors::BORDER;
    fill_rect(&mut pixmap, 0, 0, buf_w as u32, BORDER_W as u32, r, g, b, a);
    fill_rect(
        &mut pixmap,
        0,
        (buf_h - BORDER_W) as u32,
        buf_w as u32,
        BORDER_W as u32,
        r,
        g,
        b,
        a,
    );
    fill_rect(&mut pixmap, 0, 0, BORDER_W as u32, buf_h as u32, r, g, b, a);
    fill_rect(
        &mut pixmap,
        (buf_w - BORDER_W) as u32,
        0,
        BORDER_W as u32,
        buf_h as u32,
        r,
        g,
        b,
        a,
    );

    let title_x = BORDER_W + PAD_X;
    let title_y = BORDER_W + PAD_Y;
    draw_buffer(
        &mut pixmap,
        font_system,
        swash_cache,
        &title_buffer,
        title_x,
        title_y,
        Colors::TITLE,
    );

    let sep_y = title_y + title_height as i32 + 6;
    let [r, g, b, a] = Colors::SEPARATOR;
    fill_rect(
        &mut pixmap,
        (BORDER_W + PAD_X) as u32,
        sep_y as u32,
        content_w as u32,
        1,
        r,
        g,
        b,
        a,
    );

    let text_x = BORDER_W + PAD_X;
    let text_y = sep_y + TITLE_GAP - 6;

    if hidden_errors > 0 {
        let main_text = error_lines[..visible_errors].join("\n");
        let mut main_buffer = Buffer::new(font_system, text_metrics);
        main_buffer.set_size(font_system, Some(content_w as f32), None);
        main_buffer.set_text(
            font_system,
            &main_text,
            Attrs::new().family(cosmic_text::Family::Monospace),
            Shaping::Advanced,
        );
        main_buffer.shape_until_scroll(font_system, false);

        let main_height: f32 = main_buffer
            .layout_runs()
            .map(|run| run.line_height)
            .sum::<f32>();

        draw_buffer(
            &mut pixmap,
            font_system,
            swash_cache,
            &main_buffer,
            text_x,
            text_y,
            Colors::TEXT,
        );

        let more_text = format!("({hidden_errors} more...)");
        let mut more_buffer = Buffer::new(font_system, text_metrics);
        more_buffer.set_size(font_system, Some(content_w as f32), None);
        more_buffer.set_text(
            font_system,
            &more_text,
            Attrs::new().family(cosmic_text::Family::Monospace),
            Shaping::Advanced,
        );
        more_buffer.shape_until_scroll(font_system, false);

        draw_buffer(
            &mut pixmap,
            font_system,
            swash_cache,
            &more_buffer,
            text_x,
            text_y + main_height as i32,
            Colors::DIM,
        );
    } else {
        draw_buffer(
            &mut pixmap,
            font_system,
            swash_cache,
            &text_buffer,
            text_x,
            text_y,
            Colors::TEXT,
        );
    }

    Some((pixmap, buf_w as u32, buf_h as u32))
}

fn draw_buffer(
    pixmap: &mut Pixmap,
    font_system: &mut FontSystem,
    swash_cache: &mut SwashCache,
    buffer: &Buffer,
    offset_x: i32,
    offset_y: i32,
    color: Color,
) {
    buffer.draw(font_system, swash_cache, color, |x, y, w, h, color| {
        let px = x + offset_x;
        let py = y + offset_y;

        let a = color.a();
        if a == 0 {
            return;
        }

        for dy in 0..h as i32 {
            for dx in 0..w as i32 {
                let fx = px + dx;
                let fy = py + dy;

                if fx < 0 || fy < 0 || fx >= pixmap.width() as i32 || fy >= pixmap.height() as i32 {
                    continue;
                }

                let idx = (fy as u32 * pixmap.width() + fx as u32) as usize;
                let pixels = pixmap.pixels_mut();
                if idx >= pixels.len() {
                    continue;
                }

                let dst = pixels[idx];
                let blended = alpha_blend(
                    color.r(),
                    color.g(),
                    color.b(),
                    a,
                    dst.red(),
                    dst.green(),
                    dst.blue(),
                    dst.alpha(),
                );
                pixels[idx] = blended;
            }
        }
    });
}

fn fill_rect(pixmap: &mut Pixmap, x: u32, y: u32, w: u32, h: u32, r: u8, g: u8, b: u8, a: u8) {
    let pw = pixmap.width();
    let ph = pixmap.height();
    let pixels = pixmap.pixels_mut();

    for dy in 0..h {
        for dx in 0..w {
            let px = x + dx;
            let py = y + dy;
            if px >= pw || py >= ph {
                continue;
            }
            let idx = (py * pw + px) as usize;
            if idx >= pixels.len() {
                continue;
            }

            let dst = pixels[idx];
            pixels[idx] = alpha_blend(r, g, b, a, dst.red(), dst.green(), dst.blue(), dst.alpha());
        }
    }
}

fn alpha_blend(
    sr: u8,
    sg: u8,
    sb: u8,
    sa: u8,
    dr: u8,
    dg: u8,
    db: u8,
    da: u8,
) -> PremultipliedColorU8 {
    let sa_f = sa as f32 / 255.0;
    let da_f = da as f32 / 255.0;

    let out_a = sa_f + da_f * (1.0 - sa_f);
    if out_a < 1.0e-6 {
        return PremultipliedColorU8::from_rgba(0, 0, 0, 0).unwrap();
    }

    let out_r = (sr as f32 * sa_f + dr as f32 * da_f * (1.0 - sa_f)) / out_a;
    let out_g = (sg as f32 * sa_f + dg as f32 * da_f * (1.0 - sa_f)) / out_a;
    let out_b = (sb as f32 * sa_f + db as f32 * da_f * (1.0 - sa_f)) / out_a;

    let pa = (out_a * 255.0) as u8;
    let pr = (out_r * out_a) as u8;
    let pg = (out_g * out_a) as u8;
    let pb = (out_b * out_a) as u8;

    PremultipliedColorU8::from_rgba(pr, pg, pb, pa).unwrap()
}
