// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! GNU assembler (x86), ported from CodeMirror's `gas.js` in its x86 setting, which is the
//! one Kern Desktop used.

use super::{is_word, Mode, Stream};

pub(crate) struct Gas;

#[derive(Default, Clone)]
pub(crate) struct State {
    in_comment: bool,
}

const DIRECTIVES: &str = " .abort .align .altmacro .ascii .asciz .balign .balignw .balignl .bundle_align_mode .bundle_lock .bundle_unlock .byte .cfi_startproc .comm .data .def .desc .dim .double .eject .else .elseif .end .endef .endfunc .endif .equ .equiv .eqv .err .error .exitm .extern .fail .file .fill .float .func .global .gnu_attribute .hidden .hword .ident .if .incbin .include .int .internal .irp .irpc .lcomm .lflags .line .linkonce .list .ln .loc .loc_mark_labels .local .long .macro .mri .noaltmacro .nolist .octa .offset .org .p2align .popsection .previous .print .protected .psize .purgem .pushsection .quad .reloc .rept .sbttl .scl .section .set .short .single .size .skip .sleb128 .space .stab .string .struct .subsection .symver .tag .text .title .type .uleb128 .val .version .vtable_entry .vtable_inherit .warning .weak .weakref .word ";

fn register(name: &str) -> Option<&'static str> {
    match name {
        "al" => Some("variable"),
        "ah" => Some("variable"),
        "ax" => Some("variable"),
        "eax" => Some("variableName.special"),
        "rax" => Some("variableName.special"),
        "bl" => Some("variable"),
        "bh" => Some("variable"),
        "bx" => Some("variable"),
        "ebx" => Some("variableName.special"),
        "rbx" => Some("variableName.special"),
        "cl" => Some("variable"),
        "ch" => Some("variable"),
        "cx" => Some("variable"),
        "ecx" => Some("variableName.special"),
        "rcx" => Some("variableName.special"),
        "dl" => Some("variable"),
        "dh" => Some("variable"),
        "dx" => Some("variable"),
        "edx" => Some("variableName.special"),
        "rdx" => Some("variableName.special"),
        "si" => Some("variable"),
        "esi" => Some("variableName.special"),
        "rsi" => Some("variableName.special"),
        "di" => Some("variable"),
        "edi" => Some("variableName.special"),
        "rdi" => Some("variableName.special"),
        "sp" => Some("variable"),
        "esp" => Some("variableName.special"),
        "rsp" => Some("variableName.special"),
        "bp" => Some("variable"),
        "ebp" => Some("variableName.special"),
        "rbp" => Some("variableName.special"),
        "ip" => Some("variable"),
        "eip" => Some("variableName.special"),
        "rip" => Some("variableName.special"),
        "cs" => Some("keyword"),
        "ds" => Some("keyword"),
        "ss" => Some("keyword"),
        "es" => Some("keyword"),
        "fs" => Some("keyword"),
        "gs" => Some("keyword"),
        _ => None,
    }
}

fn comment(stream: &mut Stream, state: &mut State) -> Option<&'static str> {
    let mut maybe_end = false;
    while let Some(ch) = stream.next() {
        if ch == '/' && maybe_end {
            state.in_comment = false;
            break;
        }
        maybe_end = ch == '*';
    }
    Some("comment")
}

impl Mode for Gas {
    type State = State;

    fn start(&self) -> State {
        State::default()
    }

    fn token(&self, stream: &mut Stream, state: &mut State) -> Option<&'static str> {
        if state.in_comment {
            return comment(stream, state);
        }
        if stream.eat_space() {
            return None;
        }
        let ch = stream.next()?;
        if ch == '/' && stream.eat_char('*') {
            state.in_comment = true;
            return comment(stream, state);
        }
        if ch == '#' {
            stream.skip_to_end();
            return Some("comment");
        }
        if ch == '"' {
            let mut escaped = false;
            while let Some(next) = stream.next() {
                if next == '"' && !escaped {
                    break;
                }
                escaped = !escaped && next == '\\';
            }
            return Some("string");
        }
        if ch == '.' {
            stream.eat_while(is_word);
            let cur = stream.current().to_lowercase();
            return DIRECTIVES
                .contains(&format!(" {cur} "))
                .then_some("builtin");
        }
        if ch == '=' {
            stream.eat_while(is_word);
            return Some("tag");
        }
        if ch == '{' || ch == '}' {
            return Some("bracket");
        }
        if ch.is_ascii_digit() {
            if ch == '0' && stream.eat_char('x') {
                stream.eat_while(|c| c.is_ascii_hexdigit());
                return Some("number");
            }
            stream.eat_while(|c| c.is_ascii_digit());
            return Some("number");
        }
        if is_word(ch) {
            stream.eat_while(is_word);
            if stream.eat_char(':') {
                return Some("tag");
            }
            return register(&stream.current().to_lowercase());
        }
        None
    }
}
