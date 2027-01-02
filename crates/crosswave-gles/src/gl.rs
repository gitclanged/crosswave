//! GLES 3.0 entry points used by the scene player.
#![allow(non_snake_case)]
use std::ffi::{c_char, c_void};

pub const TEXTURE_2D: u32 = 0x0de1;
pub const TEXTURE0: u32 = 0x84c0;
pub const FRAMEBUFFER: u32 = 0x8d40;
pub const COLOR_ATTACHMENT0: u32 = 0x8ce0;
pub const FRAMEBUFFER_COMPLETE: u32 = 0x8cd5;
pub const COLOR_BUFFER_BIT: u32 = 0x4000;
pub const RGBA: u32 = 0x1908;
pub const UNSIGNED_BYTE: u32 = 0x1401;
pub const FLOAT: u32 = 0x1406;
pub const BLEND: u32 = 0x0be2;
pub const TRIANGLES: u32 = 4;
pub const ELEMENT_ARRAY_BUFFER: u32 = 0x8893;

#[cfg_attr(target_os = "android", link(name = "GLESv3"))]
#[cfg_attr(target_os = "ios", link(name = "OpenGLES", kind = "framework"))]
unsafe extern "C" {
    pub fn glGetError() -> u32;
    pub fn glGetIntegerv(name: u32, out: *mut i32);
    pub fn glPixelStorei(name: u32, value: i32);
    pub fn glViewport(x: i32, y: i32, w: i32, h: i32);
    pub fn glClearColor(r: f32, g: f32, b: f32, a: f32);
    pub fn glClear(mask: u32);
    pub fn glEnable(cap: u32);
    pub fn glDisable(cap: u32);
    pub fn glBlendFunc(src: u32, dst: u32);
    pub fn glBlendFuncSeparate(src: u32, dst: u32, src_alpha: u32, dst_alpha: u32);
    pub fn glCreateShader(kind: u32) -> u32;
    pub fn glShaderSource(shader: u32, count: i32, sources: *const *const c_char, lengths: *const i32);
    pub fn glCompileShader(shader: u32);
    pub fn glGetShaderInfoLog(shader: u32, size: i32, length: *mut i32, text: *mut c_char);
    pub fn glDeleteShader(shader: u32);
    pub fn glCreateProgram() -> u32;
    pub fn glAttachShader(program: u32, shader: u32);
    pub fn glLinkProgram(program: u32);
    pub fn glGetProgramiv(program: u32, name: u32, value: *mut i32);
    pub fn glUseProgram(program: u32);
    pub fn glGetUniformLocation(program: u32, name: *const c_char) -> i32;
    pub fn glUniform1i(location: i32, value: i32);
    pub fn glUniform1f(location: i32, value: f32);
    pub fn glUniform4fv(location: i32, count: i32, data: *const f32);
    pub fn glActiveTexture(unit: u32);
    pub fn glGenTextures(count: i32, names: *mut u32);
    pub fn glDeleteTextures(count: i32, names: *const u32);
    pub fn glBindTexture(target: u32, name: u32);
    pub fn glTexStorage2D(target: u32, levels: i32, format: u32, w: i32, h: i32);
    pub fn glTexSubImage2D(
        target: u32,
        level: i32,
        x: i32,
        y: i32,
        w: i32,
        h: i32,
        format: u32,
        ty: u32,
        data: *const c_void,
    );
    pub fn glTexParameteri(target: u32, name: u32, value: i32);
    pub fn glGenFramebuffers(count: i32, names: *mut u32);
    pub fn glDeleteFramebuffers(count: i32, names: *const u32);
    pub fn glBindFramebuffer(target: u32, name: u32);
    pub fn glFramebufferTexture2D(target: u32, attachment: u32, kind: u32, name: u32, level: i32);
    pub fn glCheckFramebufferStatus(target: u32) -> u32;
    pub fn glInvalidateFramebuffer(target: u32, count: i32, attachments: *const u32);
    pub fn glGenBuffers(count: i32, names: *mut u32);
    pub fn glDeleteBuffers(count: i32, names: *const u32);
    pub fn glBindBuffer(target: u32, name: u32);
    pub fn glBufferData(target: u32, len: isize, data: *const c_void, usage: u32);
    pub fn glDrawArrays(mode: u32, start: i32, count: i32);
    pub fn glDrawArraysInstanced(mode: u32, start: i32, count: i32, instances: i32);
    pub fn glDrawElements(mode: u32, count: i32, ty: u32, offset: *const c_void);
}
