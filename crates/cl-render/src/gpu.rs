//! wgpu device creation and adapter selection (§9.1).

use crate::RenderError;
use serde::{Deserialize, Serialize};

/// Description of an available GPU adapter.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AdapterInfo {
    pub name: String,
    pub backend: String,
    pub device_type: String,
    pub driver: String,
}

impl From<wgpu::AdapterInfo> for AdapterInfo {
    fn from(i: wgpu::AdapterInfo) -> Self {
        Self {
            name: i.name,
            backend: format!("{:?}", i.backend),
            device_type: format!("{:?}", i.device_type),
            driver: i.driver_info,
        }
    }
}

/// Adapter preference: `auto` prefers a working discrete GPU, otherwise a
/// substring match on the adapter name.
#[derive(Debug, Clone, Default)]
pub enum AdapterPref {
    #[default]
    Auto,
    LowPower,
    /// No graphics driver at all, if the system can do that.
    Software,
    Named(String),
}

impl AdapterPref {
    pub fn parse(s: &str) -> Self {
        match s.trim().to_ascii_lowercase().as_str() {
            "" | "auto" => Self::Auto,
            "low-power" | "integrated" => Self::LowPower,
            "software" => Self::Software,
            _ => Self::Named(s.to_owned()),
        }
    }
}

/// Shared GPU context.
#[derive(Debug, Clone)]
pub struct GpuContext {
    pub device: wgpu::Device,
    pub queue: wgpu::Queue,
    pub info: AdapterInfo,
    pub limits: wgpu::Limits,
}

/// Vulkan and GL; on Windows also Direct3D 12, for machines whose driver has neither (virtual
/// machines, Microsoft's software renderer).
fn default_backends() -> wgpu::Backends {
    let common = wgpu::Backends::VULKAN | wgpu::Backends::GL;
    if cfg!(windows) { common | wgpu::Backends::DX12 } else { common }
}

fn instance() -> wgpu::Instance {
    let backends = wgpu::Backends::from_env().unwrap_or_else(default_backends);
    wgpu::Instance::new(wgpu::InstanceDescriptor { backends, ..wgpu::InstanceDescriptor::new_without_display_handle() })
}

/// Lists all adapters.
pub fn list_adapters() -> Vec<AdapterInfo> {
    let inst = instance();
    pollster::block_on(inst.enumerate_adapters(wgpu::Backends::all()))
        .into_iter()
        .map(|a| a.get_info().into())
        .collect()
}

fn rank(backend: wgpu::Backend, device_type: wgpu::DeviceType, name: &str, pref: &AdapterPref) -> i32 {
    let backend = match backend {
        wgpu::Backend::Vulkan => 100,
        // Only when nothing else works.
        wgpu::Backend::Dx12 => -100,
        _ => 0,
    };
    let ty = match (pref, device_type) {
        (AdapterPref::Software, wgpu::DeviceType::Cpu) => 400,
        (AdapterPref::LowPower | AdapterPref::Software, wgpu::DeviceType::IntegratedGpu) => 50,
        (AdapterPref::LowPower | AdapterPref::Software, wgpu::DeviceType::DiscreteGpu) => 40,
        (_, wgpu::DeviceType::DiscreteGpu) => 50,
        (_, wgpu::DeviceType::IntegratedGpu) => 40,
        (_, wgpu::DeviceType::VirtualGpu) => 20,
        (_, wgpu::DeviceType::Cpu) => 5,
        (_, wgpu::DeviceType::Other) => 10,
    };
    let named = match pref {
        AdapterPref::Named(n) if name.to_lowercase().contains(&n.to_lowercase()) => 1000,
        _ => 0,
    };
    named + backend + ty
}

impl GpuContext {
    /// Creates a device on the best adapter for `pref`, trying candidates in
    /// rank order until one yields a working device.
    pub fn new(pref: &AdapterPref) -> Result<Self, RenderError> {
        // `FLICKLINE_ADAPTER` overrides the preference (tests, troubleshooting).
        let env_pref = std::env::var("FLICKLINE_ADAPTER").ok().map(|v| AdapterPref::parse(&v));
        let pref = env_pref.as_ref().unwrap_or(pref);
        let inst = instance();
        let mut adapters = pollster::block_on(inst.enumerate_adapters(wgpu::Backends::all()));
        adapters.sort_by_key(|a| {
            let i = a.get_info();
            -rank(i.backend, i.device_type, &i.name, pref)
        });
        let mut last_err = String::from("no adapters found");
        for adapter in adapters {
            let info: AdapterInfo = adapter.get_info().into();
            let limits = wgpu::Limits { max_texture_dimension_2d: 8192, ..wgpu::Limits::downlevel_defaults() }
                .using_resolution(adapter.limits());
            let mut features = wgpu::Features::empty();
            if adapter.features().contains(wgpu::Features::FLOAT32_FILTERABLE) {
                features |= wgpu::Features::FLOAT32_FILTERABLE;
            }
            let desc = wgpu::DeviceDescriptor {
                label: Some("flickline"),
                required_features: features,
                required_limits: limits.clone(),
                memory_hints: wgpu::MemoryHints::Performance,
                ..Default::default()
            };
            match pollster::block_on(adapter.request_device(&desc)) {
                Ok((device, queue)) => {
                    tracing::info!(adapter = %info.name, backend = %info.backend, "GPU device created");
                    device.on_uncaptured_error(std::sync::Arc::new(|e| tracing::error!(error = %e, "wgpu error")));
                    return Ok(Self { device, queue, info, limits });
                }
                Err(e) => {
                    tracing::warn!(adapter = %info.name, error = %e, "device creation failed, trying next adapter");
                    last_err = e.to_string();
                }
            }
        }
        Err(RenderError::NoDevice(last_err))
    }

    /// Blocks until all submitted work completes.
    pub fn wait(&self) {
        let _ = self.device.poll(wgpu::PollType::wait_indefinitely());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use wgpu::{Backend, DeviceType};

    #[test]
    fn direct3d_is_the_last_choice() {
        let auto = |b, t| rank(b, t, "Card", &AdapterPref::Auto);
        assert!(auto(Backend::Vulkan, DeviceType::Cpu) > auto(Backend::Dx12, DeviceType::DiscreteGpu));
        assert!(auto(Backend::Gl, DeviceType::Cpu) > auto(Backend::Dx12, DeviceType::DiscreteGpu));
        let named = AdapterPref::Named("card".into());
        assert!(
            rank(Backend::Vulkan, DeviceType::DiscreteGpu, "Card", &named)
                > rank(Backend::Dx12, DeviceType::DiscreteGpu, "Card", &named)
        );
        // Safe mode takes the software renderer, whatever it runs on.
        let soft = |b, t| rank(b, t, "Card", &AdapterPref::Software);
        assert!(soft(Backend::Dx12, DeviceType::Cpu) > soft(Backend::Vulkan, DeviceType::IntegratedGpu));
        assert!(soft(Backend::Vulkan, DeviceType::Cpu) > soft(Backend::Dx12, DeviceType::Cpu));
    }
}
