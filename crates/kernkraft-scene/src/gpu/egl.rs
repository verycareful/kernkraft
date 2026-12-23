// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! An OpenGL ES context with no window, loaded at run time, and Skia's context
//! on it. A 1 by 1 pixel buffer is made current; Skia draws into textures of
//! its own (EGL 1.4 specification).
//!
//! The display is the process's default one, which a toolkit in the same
//! process shares, so it is initialised and never terminated.

use std::ffi::{c_char, c_void, CStr, CString};
use std::ptr;
use std::sync::OnceLock;

use libloading::Library;
use skia_safe::gpu::{self, DirectContext};

use super::Refusal;

type Handle = *mut c_void;

const NONE: i32 = 0x3038;
const PBUFFER_BIT: i32 = 0x0001;
const SURFACE_TYPE: i32 = 0x3033;
const RENDERABLE_TYPE: i32 = 0x3040;
const OPENGL_ES2_BIT: i32 = 0x0004;
const RED_SIZE: i32 = 0x3024;
const GREEN_SIZE: i32 = 0x3023;
const BLUE_SIZE: i32 = 0x3022;
const ALPHA_SIZE: i32 = 0x3021;
const STENCIL_SIZE: i32 = 0x3026;
const WIDTH: i32 = 0x3057;
const HEIGHT: i32 = 0x3056;
const CONTEXT_CLIENT_VERSION: i32 = 0x3098;
const OPENGL_ES_API: u32 = 0x30A0;
/// `GL_RENDERER` of OpenGL ES.
const RENDERER: u32 = 0x1F01;

/// What a renderer's name holds where it is software: Mesa's two and Google's.
const SOFTWARE: [&str; 3] = ["llvmpipe", "softpipe", "swiftshader"];

type GetDisplay = unsafe extern "C" fn(Handle) -> Handle;
type Initialize = unsafe extern "C" fn(Handle, *mut i32, *mut i32) -> u32;
type BindApi = unsafe extern "C" fn(u32) -> u32;
type ChooseConfig = unsafe extern "C" fn(Handle, *const i32, *mut Handle, i32, *mut i32) -> u32;
type CreatePbufferSurface = unsafe extern "C" fn(Handle, Handle, *const i32) -> Handle;
type CreateContext = unsafe extern "C" fn(Handle, Handle, Handle, *const i32) -> Handle;
type MakeCurrent = unsafe extern "C" fn(Handle, Handle, Handle, Handle) -> u32;
type DestroySurface = unsafe extern "C" fn(Handle, Handle) -> u32;
type DestroyContext = unsafe extern "C" fn(Handle, Handle) -> u32;
type GetProcAddress = unsafe extern "C" fn(*const c_char) -> *const c_void;
type GetString = unsafe extern "C" fn(u32) -> *const c_char;

/// EGL and OpenGL ES, loaded once and kept: the display stays initialised and
/// the driver behind it keeps state in them.
struct Libraries {
    egl: Library,
    gles: Library,
}

static LIBRARIES: OnceLock<Result<Libraries, String>> = OnceLock::new();

/// The entry points used.
struct Functions {
    bind_api: BindApi,
    make_current: MakeCurrent,
    destroy_surface: DestroySurface,
    destroy_context: DestroyContext,
    get_proc_address: GetProcAddress,
    gles: &'static Library,
}

pub(super) struct Context {
    egl: Functions,
    display: Handle,
    surface: Handle,
    context: Handle,
}

impl Context {
    pub fn make_current(&self) -> Result<(), String> {
        // SAFETY: handles of this display, alive for as long as self.
        let current = unsafe {
            (self.egl.bind_api)(OPENGL_ES_API);
            (self.egl.make_current)(self.display, self.surface, self.surface, self.context)
        };
        if current == 0 {
            return Err("the OpenGL ES context cannot be made current".to_owned());
        }
        Ok(())
    }

    /// The address of a GL or EGL function, or null.
    fn address(&self, name: &str) -> *const c_void {
        let Ok(name) = CString::new(name) else {
            return ptr::null();
        };
        // SAFETY: looking a symbol up; Skia gives it the type its name stands
        // for.
        unsafe {
            match self
                .egl
                .gles
                .get::<unsafe extern "C" fn()>(name.as_bytes_with_nul())
            {
                Ok(found) => *found as *const c_void,
                Err(_) => (self.egl.get_proc_address)(name.as_ptr()),
            }
        }
    }

    /// The renderer's name, of the current context.
    fn renderer(&self) -> String {
        let found = self.address("glGetString");
        if found.is_null() {
            return String::new();
        }
        // SAFETY: the address of glGetString, which answers with a string the
        // driver keeps, or null.
        unsafe {
            let get_string: GetString = std::mem::transmute::<*const c_void, GetString>(found);
            let name = get_string(RENDERER);
            if name.is_null() {
                return String::new();
            }
            CStr::from_ptr(name).to_string_lossy().into_owned()
        }
    }
}

impl Drop for Context {
    fn drop(&mut self) {
        let none = ptr::null_mut();
        // SAFETY: the surface and context this made, released from the thread
        // before they are destroyed.
        unsafe {
            (self.egl.make_current)(self.display, none, none, none);
            (self.egl.destroy_context)(self.display, self.context);
            (self.egl.destroy_surface)(self.display, self.surface);
        }
    }
}

fn library(names: [&str; 2]) -> Result<Library, String> {
    names
        .iter()
        // SAFETY: the system's GL libraries, whose initialisers are meant to
        // run in any process.
        .find_map(|name| unsafe { Library::new(name) }.ok())
        .ok_or_else(|| format!("cannot load {}", names[0]))
}

/// The entry point `name` of `library`, as the function type it has.
///
/// # Safety
/// `T` must be that function's type.
unsafe fn symbol<T: Copy>(library: &Library, name: &str) -> Result<T, String> {
    // SAFETY: the caller's.
    unsafe { library.get::<T>(name.as_bytes()) }
        .map(|found| *found)
        .map_err(|error| format!("no {name}: {error}"))
}

fn libraries() -> Result<&'static Libraries, String> {
    let loaded = LIBRARIES.get_or_init(|| {
        Ok(Libraries {
            egl: library(["libEGL.so.1", "libEGL.so"])?,
            gles: library(["libGLESv2.so.2", "libGLESv2.so"])?,
        })
    });
    loaded.as_ref().map_err(Clone::clone)
}

fn context() -> Result<Context, String> {
    let Libraries { egl, gles } = libraries()?;
    // SAFETY: each type is the one EGL 1.4 gives the name.
    unsafe {
        let get_display: GetDisplay = symbol(egl, "eglGetDisplay")?;
        let initialize: Initialize = symbol(egl, "eglInitialize")?;
        let choose: ChooseConfig = symbol(egl, "eglChooseConfig")?;
        let create_surface: CreatePbufferSurface = symbol(egl, "eglCreatePbufferSurface")?;
        let create_context: CreateContext = symbol(egl, "eglCreateContext")?;
        let functions = Functions {
            bind_api: symbol(egl, "eglBindAPI")?,
            make_current: symbol(egl, "eglMakeCurrent")?,
            destroy_surface: symbol(egl, "eglDestroySurface")?,
            destroy_context: symbol(egl, "eglDestroyContext")?,
            get_proc_address: symbol(egl, "eglGetProcAddress")?,
            gles,
        };

        // EGL_DEFAULT_DISPLAY.
        let display = get_display(ptr::null_mut());
        let (mut major, mut minor) = (0, 0);
        if display.is_null() || initialize(display, &mut major, &mut minor) == 0 {
            return Err("no EGL display".to_owned());
        }
        (functions.bind_api)(OPENGL_ES_API);
        #[rustfmt::skip]
        let wanted = [
            SURFACE_TYPE, PBUFFER_BIT, RENDERABLE_TYPE, OPENGL_ES2_BIT,
            RED_SIZE, 8, GREEN_SIZE, 8, BLUE_SIZE, 8, ALPHA_SIZE, 8, STENCIL_SIZE, 8, NONE,
        ];
        let mut config = ptr::null_mut();
        let mut count = 0;
        if choose(display, wanted.as_ptr(), &mut config, 1, &mut count) == 0 || count == 0 {
            return Err("no EGL config for a pixel buffer".to_owned());
        }
        let size = [WIDTH, 1, HEIGHT, 1, NONE];
        let surface = create_surface(display, config, size.as_ptr());
        if surface.is_null() {
            return Err("no EGL pixel buffer".to_owned());
        }
        // OpenGL ES 3, else 2.
        let made = [3, 2]
            .into_iter()
            .map(|version| {
                let attributes = [CONTEXT_CLIENT_VERSION, version, NONE];
                create_context(display, config, ptr::null_mut(), attributes.as_ptr())
            })
            .find(|made| !made.is_null());
        let Some(made) = made else {
            (functions.destroy_surface)(display, surface);
            return Err("no OpenGL ES context".to_owned());
        };
        Ok(Context {
            egl: functions,
            display,
            surface,
            context: made,
        })
    }
}

/// The default display's chip, with Skia's context on it and its name.
pub(super) fn open(allow_software: bool) -> Result<(Context, DirectContext, String), Refusal> {
    let context = context().map_err(Refusal::Broken)?;
    context.make_current().map_err(Refusal::Broken)?;
    let chip = context.renderer();
    let lowered = chip.to_lowercase();
    if !allow_software && SOFTWARE.iter().any(|name| lowered.contains(name)) {
        return Err(Refusal::Software(chip));
    }
    let skia = gpu::gl::Interface::new_load_with(|name| context.address(name))
        .and_then(|interface| gpu::direct_contexts::make_gl(interface, None))
        .ok_or_else(|| Refusal::Broken(format!("Skia cannot draw on {chip}")))?;
    Ok((context, skia, chip))
}
