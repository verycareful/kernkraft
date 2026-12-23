// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! A GLES context with no window, for a plain program on a phone or a
//! PC: a 1 by 1 pbuffer made current, drawing goes to Skia's own targets.

use std::ffi::{c_void, CStr, CString};

use libloading::{Library, Symbol};

type Ptr = *mut c_void;

pub struct Context {
    egl: Library,
    gles: Library,
}

impl Context {
    pub fn new() -> Result<Context, String> {
        const EGL: [&str; 2] = ["libEGL.so", "libEGL.so.1"];
        const GLES: [&str; 2] = ["libGLESv2.so", "libGLESv2.so.2"];
        let open = |names: [&str; 2]| {
            names
                .iter()
                // SAFETY: the system's GL libraries, loaded for their documented entry points.
                .find_map(|n| unsafe { Library::new(n) }.ok())
                .ok_or(format!("cannot load {}", names[0]))
        };
        let (egl, gles) = (open(EGL)?, open(GLES)?);
        // SAFETY: the signatures are those of EGL 1.4.
        unsafe {
            let get_display: Symbol<unsafe extern "C" fn(Ptr) -> Ptr> =
                egl.get(b"eglGetDisplay").map_err(|e| e.to_string())?;
            let initialize: Symbol<unsafe extern "C" fn(Ptr, *mut i32, *mut i32) -> u32> =
                egl.get(b"eglInitialize").map_err(|e| e.to_string())?;
            let choose: Symbol<
                unsafe extern "C" fn(Ptr, *const i32, *mut Ptr, i32, *mut i32) -> u32,
            > = egl.get(b"eglChooseConfig").map_err(|e| e.to_string())?;
            let surface: Symbol<unsafe extern "C" fn(Ptr, Ptr, *const i32) -> Ptr> = egl
                .get(b"eglCreatePbufferSurface")
                .map_err(|e| e.to_string())?;
            let create: Symbol<unsafe extern "C" fn(Ptr, Ptr, Ptr, *const i32) -> Ptr> =
                egl.get(b"eglCreateContext").map_err(|e| e.to_string())?;
            let current: Symbol<unsafe extern "C" fn(Ptr, Ptr, Ptr, Ptr) -> u32> =
                egl.get(b"eglMakeCurrent").map_err(|e| e.to_string())?;

            let display = get_display(std::ptr::null_mut());
            let (mut major, mut minor) = (0, 0);
            if display.is_null() || initialize(display, &mut major, &mut minor) == 0 {
                return Err("no EGL display".into());
            }
            // EGL_SURFACE_TYPE pbuffer, EGL_RENDERABLE_TYPE ES2, RGBA 8888, stencil 8.
            let attributes = [
                0x3033, 0x0001, 0x3040, 0x0004, 0x3024, 8, 0x3023, 8, 0x3022, 8, 0x3021, 8, 0x3026,
                8, 0x3038,
            ];
            let mut config = std::ptr::null_mut();
            let mut count = 0;
            if choose(display, attributes.as_ptr(), &mut config, 1, &mut count) == 0 || count == 0 {
                return Err("no EGL config".into());
            }
            let size = [0x3057, 1, 0x3056, 1, 0x3038];
            let pbuffer = surface(display, config, size.as_ptr());
            // EGL_CONTEXT_CLIENT_VERSION 3, else 2.
            let context = [3, 2]
                .into_iter()
                .map(|v| {
                    let attributes = [0x3098, v, 0x3038];
                    create(display, config, std::ptr::null_mut(), attributes.as_ptr())
                })
                .find(|c| !c.is_null())
                .ok_or("no GLES context")?;
            if current(display, pbuffer, pbuffer, context) == 0 {
                return Err("cannot make the GLES context current".into());
            }
        }
        Ok(Context { egl, gles })
    }

    /// The driver's name for the chip, its maker and the GL version, so that a
    /// table drawn in software is not taken for a chip's.
    pub fn chip(&self) -> String {
        // GL_RENDERER, GL_VENDOR, GL_VERSION.
        [0x1F01, 0x1F00, 0x1F02]
            .map(|name| {
                // SAFETY: glGetString of GLES 2, with a context current.
                unsafe {
                    let Ok(get) = self
                        .gles
                        .get::<unsafe extern "C" fn(u32) -> *const std::ffi::c_char>(
                            b"glGetString",
                        )
                    else {
                        return "?".to_owned();
                    };
                    let text = get(name);
                    if text.is_null() {
                        "?".to_owned()
                    } else {
                        CStr::from_ptr(text).to_string_lossy().into_owned()
                    }
                }
            })
            .join(", ")
    }

    /// The address of a GL or EGL function.
    pub fn address(&self, name: &str) -> *const c_void {
        let Ok(name) = CString::new(name) else {
            return std::ptr::null();
        };
        // SAFETY: looking a symbol up; Skia gives it the type the name stands for.
        unsafe {
            if let Ok(f) = self
                .gles
                .get::<unsafe extern "C" fn()>(name.as_bytes_with_nul())
            {
                return *f as *const c_void;
            }
            let get: Result<Symbol<unsafe extern "C" fn(*const i8) -> *const c_void>, _> =
                self.egl.get(b"eglGetProcAddress");
            match get {
                Ok(get) => get(name.as_ptr().cast()),
                Err(_) => std::ptr::null(),
            }
        }
    }
}
