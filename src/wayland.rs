use std::num::NonZeroU32;

use cosmic_text::{FontSystem, SwashCache};
use smithay_client_toolkit::{
    compositor::{CompositorHandler, CompositorState},
    delegate_compositor, delegate_layer, delegate_output, delegate_registry, delegate_shm,
    output::{OutputHandler, OutputState},
    registry::{ProvidesRegistryState, RegistryState},
    registry_handlers,
    shell::{
        WaylandSurface,
        wlr_layer::{
            Anchor, KeyboardInteractivity, Layer, LayerShell, LayerShellHandler, LayerSurface,
            LayerSurfaceConfigure,
        },
    },
    shm::{Shm, ShmHandler, slot::SlotPool},
};
use wayland_client::{
    Connection, QueueHandle,
    globals::GlobalList,
    protocol::{wl_output, wl_shm, wl_surface},
};

use crate::renderer;

pub struct BannerApp {
    pub registry_state: RegistryState,
    pub output_state: OutputState,
    pub shm: Shm,
    pub pool: SlotPool,
    pub layer: LayerSurface,
    pub width: u32,
    pub height: u32,
    pub first_configure: bool,
    pub waiting_for_configure: bool,
    pub exit: bool,
    pub visible: bool,
    pub needs_redraw: bool,
    pub error_text: String,
    pub font_system: FontSystem,
    pub swash_cache: SwashCache,
}

impl BannerApp {
    pub fn new(
        globals: &GlobalList,
        qh: &QueueHandle<Self>,
        error_text: String,
        initial_visible: bool,
    ) -> Self {
        let compositor =
            CompositorState::bind(globals, qh).expect("wl_compositor is not available");
        let layer_shell = LayerShell::bind(globals, qh).expect("wlr-layer-shell is not available");
        let shm = Shm::bind(globals, qh).expect("wl_shm is not available");

        let surface = compositor.create_surface(qh);

        let layer = layer_shell.create_layer_surface(
            qh,
            surface,
            Layer::Overlay,
            Some("mango-error"),
            None,
        );

        layer.set_anchor(Anchor::TOP | Anchor::LEFT | Anchor::RIGHT);
        layer.set_exclusive_zone(0);
        layer.set_keyboard_interactivity(KeyboardInteractivity::None);
        if initial_visible {
            layer.set_size(0, 32);
            layer.commit();
        } else {
            layer.set_size(0, 0);
            layer.commit();
        }

        let pool = SlotPool::new(1920 * 300 * 4, &shm).expect("Failed to create SHM pool");

        let font_system = FontSystem::new();
        let swash_cache = SwashCache::new();

        BannerApp {
            registry_state: RegistryState::new(globals),
            output_state: OutputState::new(globals, qh),
            shm,
            pool,
            layer,
            width: 1920,
            height: if initial_visible { 32 } else { 0 },
            first_configure: true,
            waiting_for_configure: initial_visible,
            exit: false,
            visible: initial_visible,
            needs_redraw: initial_visible,
            error_text,
            font_system,
            swash_cache,
        }
    }

    pub fn draw(&mut self, _qh: &QueueHandle<Self>) {
        if self.width == 0 {
            return;
        }

        if !self.visible || self.error_text.is_empty() {}

        let (pixmap, buf_w, buf_h) = if !self.visible || self.error_text.is_empty() {
            let mut p = tiny_skia::Pixmap::new(1, 1).unwrap();
            p.fill(tiny_skia::Color::TRANSPARENT);
            (p, 1, 1)
        } else {
            let result = renderer::render_error_banner(
                &self.error_text,
                self.width,
                &mut self.font_system,
                &mut self.swash_cache,
            );
            if let Some((p, w, h)) = result {
                (p, w, h)
            } else {
                return;
            }
        };

        if buf_h != self.height {
            self.height = buf_h;
            self.layer.set_size(0, buf_h);

            self.waiting_for_configure = true;
            self.layer.wl_surface().commit();
            return;
        }

        let stride = buf_w as i32 * 4;
        let needed = (stride * buf_h as i32) as usize;
        if self.pool.len() < needed * 2 {
            self.pool.resize(needed * 2).ok();
        }

        let (buffer, canvas) = match self.pool.create_buffer(
            buf_w as i32,
            buf_h as i32,
            stride,
            wl_shm::Format::Argb8888,
        ) {
            Ok(bc) => bc,
            Err(e) => {
                eprintln!("mlint: SHM pool exhausted, skipping frame: {e}");
                return;
            }
        };

        let src = pixmap.data();
        let copy_len = src.len().min(canvas.len());

        for i in (0..copy_len).step_by(4) {
            let r = src[i];
            let g = src[i + 1];
            let b = src[i + 2];
            let a = src[i + 3];
            canvas[i] = b;
            canvas[i + 1] = g;
            canvas[i + 2] = r;
            canvas[i + 3] = a;
        }

        if buffer.attach_to(self.layer.wl_surface()).is_err() {
            eprintln!("mlint: failed to attach buffer");
            return;
        }
        self.layer
            .wl_surface()
            .damage_buffer(0, 0, buf_w as i32, buf_h as i32);
        self.layer.commit();

        self.needs_redraw = false;
    }

    pub fn update_error(&mut self, text: String, qh: &QueueHandle<Self>) {
        self.error_text = text;
        self.needs_redraw = true;
        if self.width > 0 && self.visible && !self.waiting_for_configure {
            self.draw(qh);
        }
    }

    pub fn set_visible(&mut self, visible: bool, _qh: &QueueHandle<Self>) {
        if self.visible == visible {
            return;
        }

        self.visible = visible;

        if visible {
            self.waiting_for_configure = true;
            self.needs_redraw = true;
            self.height = 32;
            self.layer.set_size(0, 32);
            self.layer.commit();
        } else {
            self.waiting_for_configure = true;
            self.needs_redraw = true;
            self.height = 1;
            self.layer.set_size(0, 1);
            self.layer.commit();
        }
    }
}

impl CompositorHandler for BannerApp {
    fn scale_factor_changed(
        &mut self,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
        _surface: &wl_surface::WlSurface,
        _new_factor: i32,
    ) {
    }

    fn transform_changed(
        &mut self,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
        _surface: &wl_surface::WlSurface,
        _new_transform: wl_output::Transform,
    ) {
    }

    fn frame(
        &mut self,
        _conn: &Connection,
        qh: &QueueHandle<Self>,
        _surface: &wl_surface::WlSurface,
        _time: u32,
    ) {
        if self.needs_redraw && !self.waiting_for_configure && self.visible {
            self.draw(qh);
        }
    }

    fn surface_enter(
        &mut self,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
        _surface: &wl_surface::WlSurface,
        _output: &wl_output::WlOutput,
    ) {
    }

    fn surface_leave(
        &mut self,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
        _surface: &wl_surface::WlSurface,
        _output: &wl_output::WlOutput,
    ) {
    }
}

impl OutputHandler for BannerApp {
    fn output_state(&mut self) -> &mut OutputState {
        &mut self.output_state
    }

    fn new_output(
        &mut self,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
        _output: wl_output::WlOutput,
    ) {
    }

    fn update_output(
        &mut self,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
        _output: wl_output::WlOutput,
    ) {
    }

    fn output_destroyed(
        &mut self,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
        _output: wl_output::WlOutput,
    ) {
    }
}

impl LayerShellHandler for BannerApp {
    fn closed(&mut self, _conn: &Connection, _qh: &QueueHandle<Self>, _layer: &LayerSurface) {
        self.exit = true;
    }

    fn configure(
        &mut self,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
        _layer: &LayerSurface,
        configure: LayerSurfaceConfigure,
        _serial: u32,
    ) {
        self.width = NonZeroU32::new(configure.new_size.0).map_or(1920, NonZeroU32::get);

        if self.first_configure {
            self.first_configure = false;
            self.waiting_for_configure = false;
            self.needs_redraw = true;
        } else if self.waiting_for_configure {
            self.waiting_for_configure = false;
            self.needs_redraw = true;
        }
    }
}

impl ShmHandler for BannerApp {
    fn shm_state(&mut self) -> &mut Shm {
        &mut self.shm
    }
}

impl ProvidesRegistryState for BannerApp {
    fn registry(&mut self) -> &mut RegistryState {
        &mut self.registry_state
    }

    registry_handlers![OutputState,];
}

delegate_compositor!(BannerApp);
delegate_output!(BannerApp);
delegate_layer!(BannerApp);
delegate_shm!(BannerApp);
delegate_registry!(BannerApp);
