// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! VB.NET and VBScript, ported from CodeMirror's `vb.js` and `vbscript.js` (the plain
//! VBScript, not the ASP variant). Indentation is left out. Strings end at the line's end in
//! both, so no state goes from one line to the next.

use super::{re, Mode, Stream};

pub(crate) struct VbNet;
pub(crate) struct VbScript;

const VBS_KEYWORDS: &str = r"(?i)((dim)|(redim)|(then)|(until)|(randomize)|(byval)|(byref)|(new)|(property)|(exit)|(in)|(const)|(private)|(public)|(get)|(set)|(let)|(stop)|(on error resume next)|(on error goto 0)|(option explicit)|(call)|(me))\b";
const VBS_ATOMS: &str = r"(?i)((true)|(false)|(nothing)|(empty)|(null))\b";
const VBS_FUNCS: &str = r"(?i)((abs)|(array)|(asc)|(atn)|(cbool)|(cbyte)|(ccur)|(cdate)|(cdbl)|(chr)|(cint)|(clng)|(cos)|(csng)|(cstr)|(date)|(dateadd)|(datediff)|(datepart)|(dateserial)|(datevalue)|(day)|(escape)|(eval)|(execute)|(exp)|(filter)|(formatcurrency)|(formatdatetime)|(formatnumber)|(formatpercent)|(getlocale)|(getobject)|(getref)|(hex)|(hour)|(inputbox)|(instr)|(instrrev)|(int)|(fix)|(isarray)|(isdate)|(isempty)|(isnull)|(isnumeric)|(isobject)|(join)|(lbound)|(lcase)|(left)|(len)|(loadpicture)|(log)|(ltrim)|(rtrim)|(trim)|(maths)|(mid)|(minute)|(month)|(monthname)|(msgbox)|(now)|(oct)|(replace)|(rgb)|(right)|(rnd)|(round)|(scriptengine)|(scriptenginebuildversion)|(scriptenginemajorversion)|(scriptengineminorversion)|(second)|(setlocale)|(sgn)|(sin)|(space)|(split)|(sqr)|(strcomp)|(string)|(strreverse)|(tan)|(time)|(timer)|(timeserial)|(timevalue)|(typename)|(ubound)|(ucase)|(unescape)|(vartype)|(weekday)|(weekdayname)|(year))\b";
const VBS_OBJS: &str = r"(?i)((WScript)|(err)|(debug)|(RegExp)|(vbBlack)|(vbRed)|(vbGreen)|(vbYellow)|(vbBlue)|(vbMagenta)|(vbCyan)|(vbWhite)|(vbBinaryCompare)|(vbTextCompare)|(vbSunday)|(vbMonday)|(vbTuesday)|(vbWednesday)|(vbThursday)|(vbFriday)|(vbSaturday)|(vbUseSystemDayOfWeek)|(vbFirstJan1)|(vbFirstFourDays)|(vbFirstFullWeek)|(vbGeneralDate)|(vbLongDate)|(vbShortDate)|(vbLongTime)|(vbShortTime)|(vbObjectError)|(vbOKOnly)|(vbOKCancel)|(vbAbortRetryIgnore)|(vbYesNoCancel)|(vbYesNo)|(vbRetryCancel)|(vbCritical)|(vbQuestion)|(vbExclamation)|(vbInformation)|(vbDefaultButton1)|(vbDefaultButton2)|(vbDefaultButton3)|(vbDefaultButton4)|(vbApplicationModal)|(vbSystemModal)|(vbOK)|(vbCancel)|(vbAbort)|(vbRetry)|(vbIgnore)|(vbYes)|(vbNo)|(vbCr)|(VbCrLf)|(vbFormFeed)|(vbLf)|(vbNewLine)|(vbNullChar)|(vbNullString)|(vbTab)|(vbVerticalTab)|(vbUseDefault)|(vbTrue)|(vbFalse)|(vbEmpty)|(vbNull)|(vbInteger)|(vbLong)|(vbSingle)|(vbDouble)|(vbCurrency)|(vbDate)|(vbString)|(vbObject)|(vbError)|(vbBoolean)|(vbVariant)|(vbDataObject)|(vbDecimal)|(vbByte)|(vbArray))\b";
const VBS_KNOWN: &str = r"(?i)((clear)|(execute)|(raise)|(replace)|(test)|(write)|(writeline)|(close)|(open)|(state)|(eof)|(update)|(addnew)|(end)|(createobject)|(quit)|(description)|(firstindex)|(global)|(helpcontext)|(helpfile)|(ignorecase)|(length)|(number)|(pattern)|(source)|(value)|(count))\b";
const VBS_KNOWN_WORDS: &[&str] = &[
    "clear",
    "execute",
    "raise",
    "replace",
    "test",
    "write",
    "writeline",
    "close",
    "open",
    "state",
    "eof",
    "update",
    "addnew",
    "end",
    "createobject",
    "quit",
    "description",
    "firstindex",
    "global",
    "helpcontext",
    "helpfile",
    "ignorecase",
    "length",
    "number",
    "pattern",
    "source",
    "value",
    "count",
];
const VBN_OPERATORS: &str =
    r"(?i)((and)|(andalso)|(or)|(orelse)|(xor)|(in)|(not)|(is)|(isnot)|(like))\b";
const VBN_KEYWORDS: &str = r"(?i)((#const)|(#else)|(#elseif)|(#end)|(#if)|(#region)|(addhandler)|(addressof)|(alias)|(as)|(byref)|(byval)|(cbool)|(cbyte)|(cchar)|(cdate)|(cdbl)|(cdec)|(cint)|(clng)|(cobj)|(compare)|(const)|(continue)|(csbyte)|(cshort)|(csng)|(cstr)|(cuint)|(culng)|(cushort)|(declare)|(default)|(delegate)|(dim)|(directcast)|(each)|(erase)|(error)|(event)|(exit)|(explicit)|(false)|(for)|(friend)|(gettype)|(goto)|(handles)|(implements)|(imports)|(infer)|(inherits)|(interface)|(isfalse)|(istrue)|(lib)|(me)|(mod)|(mustinherit)|(mustoverride)|(my)|(mybase)|(myclass)|(namespace)|(narrowing)|(new)|(nothing)|(notinheritable)|(notoverridable)|(of)|(off)|(on)|(operator)|(option)|(optional)|(out)|(overloads)|(overridable)|(overrides)|(paramarray)|(partial)|(private)|(protected)|(public)|(raiseevent)|(readonly)|(redim)|(removehandler)|(resume)|(return)|(shadows)|(shared)|(static)|(step)|(stop)|(strict)|(then)|(throw)|(to)|(true)|(trycast)|(typeof)|(until)|(until)|(when)|(widening)|(withevents)|(writeonly))\b";
const VBN_TYPES: &str = r"(?i)((object)|(boolean)|(char)|(string)|(byte)|(sbyte)|(short)|(ushort)|(int16)|(uint16)|(integer)|(uinteger)|(int32)|(uint32)|(long)|(ulong)|(int64)|(uint64)|(decimal)|(single)|(double)|(float)|(date)|(datetime)|(intptr)|(uintptr))\b";

/// A string after its opening quote; it ends at the next quote or the line's end.
fn string(stream: &mut Stream) -> Option<&'static str> {
    while !stream.eol() {
        stream.eat_while(|c| c != '\'' && c != '"');
        if stream.match_str("\"", true, false) {
            break;
        }
        stream.eat(|c| c == '\'' || c == '"');
    }
    Some("string")
}

/// The number at the reading position, if one starts here; `suffix_f` allows the F after a
/// decimal number (VB.NET).
fn number(stream: &mut Stream, suffix_f: bool) -> bool {
    let float = if suffix_f {
        stream.match_re(re!(stream r"(?i)\d*\.\d+F?")).is_some()
            || stream.match_re(re!(stream r"\d+\.\d*F?")).is_some()
            || stream.match_re(re!(stream r"\.\d+F?")).is_some()
    } else {
        stream.match_re(re!(stream r"(?i)\d*\.\d+")).is_some()
            || stream.match_re(re!(stream r"\d+\.\d*")).is_some()
            || stream.match_re(re!(stream r"\.\d+")).is_some()
    };
    if float {
        stream.eat(|c| c == 'J' || c == 'j');
        return true;
    }
    let int = if stream.match_re(re!(stream r"(?i)&H[0-9a-f]+")).is_some()
        || stream.match_re(re!(stream r"(?i)&O[0-7]+")).is_some()
    {
        true
    } else if stream.match_re(re!(stream r"[1-9]\d*F?")).is_some() {
        stream.eat(|c| c == 'J' || c == 'j');
        true
    } else {
        stream.match_re(re!(stream r"(?i)0(?![\dx])")).is_some()
    };
    if int {
        stream.eat(|c| c == 'L' || c == 'l');
    }
    int
}

fn vbnet_base(stream: &mut Stream) -> Option<&'static str> {
    if stream.eat_space() {
        return None;
    }
    if stream.peek() == Some('\'') {
        stream.skip_to_end();
        return Some("comment");
    }
    if stream.looking_at(re!(stream r"(?i)((&H)|(&O))?[0-9.a-f]")) && number(stream, true) {
        return Some("number");
    }
    if stream.match_str("\"", true, false) {
        return string(stream);
    }
    if stream
        .match_re(re!(stream r"((//=)|(>>=)|(<<=)|(\*\*=))"))
        .is_some()
        || stream
            .match_re(re!(stream r"((\+=)|(\-=)|(\*=)|(%=)|(/=)|(&=)|(\|=)|(\^=))"))
            .is_some()
    {
        return None;
    }
    if stream
        .match_re(re!(stream r"((==)|(<>)|(<=)|(>=)|(<>)|(<<)|(>>)|(//)|(\*\*))"))
        .is_some()
        || stream.match_re(re!(stream r"[+\-*/%&\\|\^~<>!]")).is_some()
        || stream.match_re(re!(stream VBN_OPERATORS)).is_some()
    {
        return Some("operator");
    }
    if stream.match_re(re!(stream r"[()\[\]{}@,:`=;.]")).is_some() {
        return None;
    }
    let keywordish = r"(?i)((do)|(class)|(module)|(sub)|(enum)|(select)|(while)|(if)|(function)|(get)|(set)|(property)|(try)|(structure)|(synclock)|(using)|(with)|(else)|(elseif)|(case)|(catch)|(finally)|(end)|(next)|(loop))\b";
    if stream.match_re(re!(stream keywordish)).is_some()
        || stream.match_re(re!(stream VBN_TYPES)).is_some()
        || stream.match_re(re!(stream VBN_KEYWORDS)).is_some()
    {
        return Some("keyword");
    }
    if stream
        .match_re(re!(stream r"[_A-Za-z][_A-Za-z0-9]*"))
        .is_some()
    {
        return Some("variable");
    }
    stream.next();
    Some("error")
}

fn vbscript_base(stream: &mut Stream) -> Option<&'static str> {
    if stream.eat_space() {
        return None;
    }
    if stream.peek() == Some('\'') || stream.match_re(re!(stream r"(?i)((rem))\b")).is_some() {
        stream.skip_to_end();
        return Some("comment");
    }
    if stream.looking_at(re!(stream r"(?i)((&H)|(&O))?[0-9.]"))
        && !stream.looking_at(re!(stream r"(?i)((&H)|(&O))?[0-9.]+[a-z_]"))
        && number(stream, false)
    {
        return Some("number");
    }
    if stream.match_str("\"", true, false) {
        return string(stream);
    }
    if stream.match_re(re!(stream r"((<>)|(<=)|(>=))")).is_some()
        || stream.match_re(re!(stream r"[+\-*/&\\\^<>=]")).is_some()
        || stream
            .match_re(re!(stream r"(?i)((and)|(or)|(not)|(xor)|(is)|(mod)|(eqv)|(imp))\b"))
            .is_some()
    {
        return Some("operator");
    }
    if stream.match_re(re!(stream r"[.,]")).is_some() {
        return None;
    }
    if stream.match_re(re!(stream r"[()]")).is_some() {
        return Some("bracket");
    }
    let keywordish = r"(?i)((on error resume next)|(exit)|(do)|(class)|(sub)|(select)|(while)|(if)|(function)|(property)|(with)|(for)|(else)|(elseif)|(case)|(end)|(next)|(loop)|(wend))\b";
    if stream.match_re(re!(stream keywordish)).is_some()
        || stream.match_re(re!(stream VBS_KEYWORDS)).is_some()
    {
        return Some("keyword");
    }
    if stream.match_re(re!(stream VBS_ATOMS)).is_some() {
        return Some("atom");
    }
    if stream.match_re(re!(stream VBS_KNOWN)).is_some() {
        return Some("variableName.special");
    }
    if stream.match_re(re!(stream VBS_FUNCS)).is_some()
        || stream.match_re(re!(stream VBS_OBJS)).is_some()
    {
        return Some("builtin");
    }
    if stream
        .match_re(re!(stream r"[A-Za-z][_A-Za-z0-9]*"))
        .is_some()
    {
        return Some("variable");
    }
    stream.next();
    Some("error")
}

impl Mode for VbNet {
    type State = ();

    fn start(&self) {}

    fn token(&self, stream: &mut Stream, _state: &mut ()) -> Option<&'static str> {
        let style = vbnet_base(stream);
        if stream.current() == "." {
            // A member after a dot: the original reads one more token into this one.
            let style = vbnet_base(stream);
            return Some(if style == Some("variable") {
                "variable"
            } else {
                "error"
            });
        }
        style
    }
}

impl Mode for VbScript {
    type State = ();

    fn start(&self) {}

    fn token(&self, stream: &mut Stream, _state: &mut ()) -> Option<&'static str> {
        let style = vbscript_base(stream);
        if stream.current() == "." {
            let style = vbscript_base(stream);
            return match style {
                Some(s) if s.starts_with("variable") || s == "builtin" || s == "keyword" => {
                    let member = stream.current().get(1..).unwrap_or("").to_string();
                    if VBS_KNOWN_WORDS.iter().any(|w| *w == member) {
                        Some("keyword")
                    } else if s == "builtin" || s == "keyword" {
                        Some("variable")
                    } else {
                        Some(s)
                    }
                }
                _ => Some("error"),
            };
        }
        style
    }
}
