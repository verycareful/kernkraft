// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! A Vulkan 1.1 device with no window, loaded at run time, and Skia's context
//! on it (Vulkan 1.1 specification, chapters 4 and 5).

use std::ffi::{c_void, CStr};
use std::ptr;

use ash::vk::{self, Handle};
use skia_safe::gpu::{self, DirectContext};

use super::Refusal;

/// Skia's lowest, and what phones of 2018 on have.
const VERSION: u32 = vk::API_VERSION_1_1;

struct Instance {
    raw: ash::Instance,
    // Holds the library open for as long as the instance lives.
    entry: ash::Entry,
}

impl Drop for Instance {
    fn drop(&mut self) {
        // SAFETY: every object made from the instance is destroyed by now.
        unsafe { self.raw.destroy_instance(None) }
    }
}

struct Logical(ash::Device);

impl Drop for Logical {
    fn drop(&mut self) {
        // SAFETY: the context that submitted to the device is dropped by now,
        // and waiting on a lost device only returns its error.
        unsafe {
            let _ = self.0.device_wait_idle();
            self.0.destroy_device(None);
        }
    }
}

pub(super) struct Device {
    // Before the instance, so that it is destroyed first.
    _logical: Logical,
    _instance: Instance,
}

/// A device that Skia could draw on.
struct Chip {
    handle: vk::PhysicalDevice,
    queue_family: u32,
    name: String,
    kind: vk::PhysicalDeviceType,
}

/// A discrete chip before an integrated one, and software last.
fn rank(kind: vk::PhysicalDeviceType) -> u8 {
    match kind {
        vk::PhysicalDeviceType::DISCRETE_GPU => 0,
        vk::PhysicalDeviceType::INTEGRATED_GPU => 1,
        vk::PhysicalDeviceType::VIRTUAL_GPU => 2,
        vk::PhysicalDeviceType::CPU => 4,
        _ => 3,
    }
}

fn broken(what: &str) -> impl FnOnce(vk::Result) -> Refusal + '_ {
    move |error| Refusal::Broken(format!("{what}: {error}"))
}

fn instance() -> Result<Instance, Refusal> {
    // SAFETY: the system's Vulkan loader, used through its documented entry
    // points.
    let entry = unsafe { ash::Entry::load() }
        .map_err(|error| Refusal::Broken(format!("no Vulkan library: {error}")))?;
    // SAFETY: a loader without this entry point is Vulkan 1.0.
    let version = unsafe { entry.try_enumerate_instance_version() }
        .map_err(broken("no Vulkan version"))?
        .unwrap_or(vk::API_VERSION_1_0);
    if version < VERSION {
        return Err(Refusal::Broken("the system has Vulkan 1.0 only".to_owned()));
    }
    let application = vk::ApplicationInfo::default().api_version(VERSION);
    let create = vk::InstanceCreateInfo::default().application_info(&application);
    // SAFETY: the structures live for the call, which asks for no extension.
    let raw =
        unsafe { entry.create_instance(&create, None) }.map_err(broken("no Vulkan instance"))?;
    Ok(Instance { raw, entry })
}

/// The devices with Vulkan 1.1 and a queue that draws, the best first.
fn chips(instance: &Instance) -> Result<Vec<Chip>, Refusal> {
    let raw = &instance.raw;
    // SAFETY: the instance is alive, and so are the handles it lists.
    let handles =
        unsafe { raw.enumerate_physical_devices() }.map_err(broken("no Vulkan device"))?;
    let mut chips: Vec<Chip> = handles
        .into_iter()
        .filter_map(|handle| {
            // SAFETY: a handle of this instance.
            let properties = unsafe { raw.get_physical_device_properties(handle) };
            // SAFETY: as above.
            let families = unsafe { raw.get_physical_device_queue_family_properties(handle) };
            let queue_family = families
                .iter()
                .zip(0..)
                .find(|(family, _)| family.queue_flags.contains(vk::QueueFlags::GRAPHICS))?
                .1;
            let name = properties
                .device_name_as_c_str()
                .map(CStr::to_string_lossy)
                .unwrap_or_default()
                .into_owned();
            (properties.api_version >= VERSION).then_some(Chip {
                handle,
                queue_family,
                name,
                kind: properties.device_type,
            })
        })
        .collect();
    chips.sort_by_key(|chip| rank(chip.kind));
    Ok(chips)
}

fn logical(instance: &Instance, chip: &Chip) -> Result<Logical, vk::Result> {
    let queues = [vk::DeviceQueueCreateInfo::default()
        .queue_family_index(chip.queue_family)
        .queue_priorities(&[1.0])];
    let create = vk::DeviceCreateInfo::default().queue_create_infos(&queues);
    // SAFETY: one queue of a family the device has, and no extension or
    // feature asked for.
    unsafe { instance.raw.create_device(chip.handle, &create, None) }.map(Logical)
}

/// Skia's context on `device`, which the caller keeps for as long as it.
fn skia(instance: &Instance, chip: &Chip, device: &Logical) -> Option<DirectContext> {
    let get_proc = |of: gpu::vk::GetProcOf| {
        // SAFETY: Skia asks by the name of an entry point, with handles that
        // are the ones given to it below.
        let found = unsafe {
            match of {
                gpu::vk::GetProcOf::Instance(handle, name) => instance
                    .entry
                    .get_instance_proc_addr(vk::Instance::from_raw(handle as u64), name),
                gpu::vk::GetProcOf::Device(handle, name) => instance
                    .raw
                    .get_device_proc_addr(vk::Device::from_raw(handle as u64), name),
            }
        };
        found.map_or(ptr::null(), |entry| entry as *const c_void)
    };
    // SAFETY: queue 0 of the family the device was made with.
    let queue = unsafe { device.0.get_device_queue(chip.queue_family, 0) };
    // SAFETY: the handles are live and outlive the backend context, which is
    // dropped at the end of this function, and the Skia context, which the
    // caller drops before them.
    unsafe {
        let backend = gpu::vk::BackendContext::new_builder(
            instance.raw.handle().as_raw() as usize as _,
            chip.handle.as_raw() as usize as _,
            device.0.handle().as_raw() as usize as _,
            (queue.as_raw() as usize as _, chip.queue_family as usize),
            &get_proc,
            Some(gpu::vk::Version::new(1, 1, 0)),
        )
        .build();
        gpu::direct_contexts::make_vulkan(&backend, None)
    }
}

/// The best device Skia can draw on, with Skia's context on it and its name.
pub(super) fn open(allow_software: bool) -> Result<(Device, DirectContext, String), Refusal> {
    let instance = instance()?;
    let mut failed = None;
    let mut software = None;
    for chip in chips(&instance)? {
        if chip.kind == vk::PhysicalDeviceType::CPU && !allow_software {
            software = Some(chip.name);
            continue;
        }
        let device = match logical(&instance, &chip) {
            Ok(device) => device,
            Err(error) => {
                failed.get_or_insert(format!("{} gives no device: {error}", chip.name));
                continue;
            }
        };
        match skia(&instance, &chip, &device) {
            Some(context) => {
                let device = Device {
                    _logical: device,
                    _instance: instance,
                };
                return Ok((device, context, chip.name));
            }
            None => {
                failed.get_or_insert(format!("Skia cannot draw on {}", chip.name));
            }
        }
    }
    Err(match (failed, software) {
        (Some(why), _) => Refusal::Broken(why),
        (None, Some(name)) => Refusal::Software(name),
        (None, None) => Refusal::Broken("no device has Vulkan 1.1 and can draw".to_owned()),
    })
}
