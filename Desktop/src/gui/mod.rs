use eframe::egui;

mod app;
mod backend;
mod cable;
mod cable_view;
mod chart;
mod fleet;
mod history;
mod pd;
mod record;
mod shares;
mod theme;

pub fn run(recording: Option<std::path::PathBuf>) -> eframe::Result {
    let mut gpu = eframe::egui_wgpu::WgpuConfiguration::default();
    if let eframe::egui_wgpu::WgpuSetup::CreateNew(setup) = &mut gpu.wgpu_setup {
        setup.power_preference = wgpu::PowerPreference::LowPower;
        if cfg!(windows) && wgpu::Backends::from_env().is_none() {
            setup.instance_descriptor.backends = wgpu::Backends::DX12;
        }
    }
    let options = eframe::NativeOptions {
        wgpu_options: gpu,
        renderer: eframe::Renderer::Wgpu,
        viewport: egui::ViewportBuilder::default()
            .with_title("PowerZ Link")
            .with_decorations(false)
            .with_inner_size([1280.0, 818.0])
            .with_min_inner_size([1024.0, 675.0]),
        ..Default::default()
    };
    eframe::run_native(
        "PowerZ Link",
        options,
        Box::new(move |cc| Ok(Box::new(app::Desktop::new(cc, recording)?))),
    )
}
