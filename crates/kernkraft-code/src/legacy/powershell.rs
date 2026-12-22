// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! PowerShell, ported from CodeMirror's `powershell.js`, with its word patterns rebuilt the
//! way the original builds them.

use super::{re, Mode, Stream};

pub(crate) struct PowerShell;

const KEYWORDS: &str = r#"(?i)(begin|break|catch|continue|data|default|do|dynamicparam|else|elseif|end|exit|filter|finally|for|foreach|from|function|if|in|param|process|return|switch|throw|trap|try|until|where|while)(?=[^A-Za-z\d\-_]|$)"#;
const OPERATORS: &str = r#"(?i)(-(f|b?not|[ic]?split|join|is(not)?|as|[ic]?(eq|ne|[gl][te])|[ic]?(not)?(like|match|contains)|[ic]?replace|b?(and|or|xor))\b|[+\-*\/%]=|\+\+|--|\.\.|[+\-*&^%:=!|\/]|<(?!#)|(?!#)>)"#;
const BUILTINS: &str = r#"(?i)([A-Z]:|%|\?|(Add-(Computer|Content|History|Member|PSSnapin|Type)|Checkpoint-Computer|Clear-(Content|EventLog|History|Host|Item(Property)?|Variable)|Compare-Object|Complete-Transaction|Connect-PSSession|ConvertFrom-(Csv|Json|SecureString|StringData)|Convert-Path|ConvertTo-(Csv|Html|Json|SecureString|Xml)|Copy-Item(Property)?|Debug-Process|Disable-(ComputerRestore|PSBreakpoint|PSRemoting|PSSessionConfiguration)|Disconnect-PSSession|Enable-(ComputerRestore|PSBreakpoint|PSRemoting|PSSessionConfiguration)|(Enter|Exit)-PSSession|Export-(Alias|Clixml|Console|Counter|Csv|FormatData|ModuleMember|PSSession)|ForEach-Object|Format-(Custom|List|Table|Wide)|Get-(Acl|Alias|AuthenticodeSignature|ChildItem|Command|ComputerRestorePoint|Content|ControlPanelItem|Counter|Credential|Culture|Date|Event|EventLog|EventSubscriber|ExecutionPolicy|FormatData|Help|History|Host|HotFix|Item|ItemProperty|Job|Location|Member|Module|PfxCertificate|Process|PSBreakpoint|PSCallStack|PSDrive|PSProvider|PSSession|PSSessionConfiguration|PSSnapin|Random|Service|TraceSource|Transaction|TypeData|UICulture|Unique|Variable|Verb|WinEvent|WmiObject)|Group-Object|Import-(Alias|Clixml|Counter|Csv|LocalizedData|Module|PSSession)|ImportSystemModules|Invoke-(Command|Expression|History|Item|RestMethod|WebRequest|WmiMethod)|Join-Path|Limit-EventLog|Measure-(Command|Object)|Move-Item(Property)?|New-(Alias|Event|EventLog|Item(Property)?|Module|ModuleManifest|Object|PSDrive|PSSession|PSSessionConfigurationFile|PSSessionOption|PSTransportOption|Service|TimeSpan|Variable|WebServiceProxy|WinEvent)|Out-(Default|File|GridView|Host|Null|Printer|String)|Pause|(Pop|Push)-Location|Read-Host|Receive-(Job|PSSession)|Register-(EngineEvent|ObjectEvent|PSSessionConfiguration|WmiEvent)|Remove-(Computer|Event|EventLog|Item(Property)?|Job|Module|PSBreakpoint|PSDrive|PSSession|PSSnapin|TypeData|Variable|WmiObject)|Rename-(Computer|Item(Property)?)|Reset-ComputerMachinePassword|Resolve-Path|Restart-(Computer|Service)|Restore-Computer|Resume-(Job|Service)|Save-Help|Select-(Object|String|Xml)|Send-MailMessage|Set-(Acl|Alias|AuthenticodeSignature|Content|Date|ExecutionPolicy|Item(Property)?|Location|PSBreakpoint|PSDebug|PSSessionConfiguration|Service|StrictMode|TraceSource|Variable|WmiInstance)|Show-(Command|ControlPanelItem|EventLog)|Sort-Object|Split-Path|Start-(Job|Process|Service|Sleep|Transaction|Transcript)|Stop-(Computer|Job|Process|Service|Transcript)|Suspend-(Job|Service)|TabExpansion2|Tee-Object|Test-(ComputerSecureChannel|Connection|ModuleManifest|Path|PSSessionConfigurationFile)|Trace-Command|Unblock-File|Undo-Transaction|Unregister-(Event|PSSessionConfiguration)|Update-(FormatData|Help|List|TypeData)|Use-Transaction|Wait-(Event|Job|Process)|Where-Object|Write-(Debug|Error|EventLog|Host|Output|Progress|Verbose|Warning)|cd|help|mkdir|more|oss|prompt|ac|asnp|cat|cd|chdir|clc|clear|clhy|cli|clp|cls|clv|cnsn|compare|copy|cp|cpi|cpp|cvpa|dbp|del|diff|dir|dnsn|ebp|echo|epal|epcsv|epsn|erase|etsn|exsn|fc|fl|foreach|ft|fw|gal|gbp|gc|gci|gcm|gcs|gdr|ghy|gi|gjb|gl|gm|gmo|gp|gps|group|gsn|gsnp|gsv|gu|gv|gwmi|h|history|icm|iex|ihy|ii|ipal|ipcsv|ipmo|ipsn|irm|ise|iwmi|iwr|kill|lp|ls|man|md|measure|mi|mount|move|mp|mv|nal|ndr|ni|nmo|npssc|nsn|nv|ogv|oh|popd|ps|pushd|pwd|r|rbp|rcjb|rcsn|rd|rdr|ren|ri|rjb|rm|rmdir|rmo|rni|rnp|rp|rsn|rsnp|rujb|rv|rvpa|rwmi|sajb|sal|saps|sasv|sbp|sc|select|set|shcm|si|sl|sleep|sls|sort|sp|spjb|spps|spsv|start|sujb|sv|swmi|tee|trcm|type|where|wjb|write)|\$([$?^_]|Args|ConfirmPreference|ConsoleFileName|DebugPreference|Error|ErrorActionPreference|ErrorView|ExecutionContext|FormatEnumerationLimit|Home|Host|Input|MaximumAliasCount|MaximumDriveCount|MaximumErrorCount|MaximumFunctionCount|MaximumHistoryCount|MaximumVariableCount|MyInvocation|NestedPromptLevel|OutputEncoding|Pid|Profile|ProgressPreference|PSBoundParameters|PSCommandPath|PSCulture|PSDefaultParameterValues|PSEmailServer|PSHome|PSScriptRoot|PSSessionApplicationName|PSSessionConfigurationName|PSSessionOption|PSUICulture|PSVersionTable|Pwd|ShellId|StackTrace|VerbosePreference|WarningPreference|WhatIfPreference|Event|EventArgs|EventSubscriber|Sender|Matches|Ofs|ForEach|LastExitCode|PSCmdlet|PSItem|PSSenderInfo|This|true|false|null))(?=[^A-Za-z\d\-_]|$)"#;

#[derive(Default, Clone, Copy, PartialEq)]
enum Tokenize {
    #[default]
    Base,
    DoubleQuote,
    StringInterpolation,
    Comment,
    Variable,
    VariableWithBraces,
    MultiString,
    HereStringInterpolation,
}

/// Where to go back to after an interpolation, and when.
#[derive(Clone, Copy)]
struct Return {
    /// Go back once the bracket nesting is down to this, or at once when none.
    nesting: Option<i32>,
    to: Tokenize,
}

#[derive(Default, Clone)]
pub(crate) struct State {
    tokenize: Tokenize,
    return_stack: Vec<Return>,
    bracket_nesting: i32,
    start_quote: char,
}

fn is_var_name(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_' || c == '-' || c == ':'
}

fn run(stream: &mut Stream, state: &mut State, which: Tokenize) -> Option<&'static str> {
    match which {
        Tokenize::Base => base(stream, state),
        Tokenize::DoubleQuote => double_quote(stream, state),
        Tokenize::StringInterpolation => interpolation(stream, state, Tokenize::DoubleQuote),
        Tokenize::Comment => comment(stream, state),
        Tokenize::Variable => variable(stream, state),
        Tokenize::VariableWithBraces => variable_with_braces(stream, state),
        Tokenize::MultiString => multi_string(stream, state),
        Tokenize::HereStringInterpolation => interpolation(stream, state, Tokenize::MultiString),
    }
}

fn base(stream: &mut Stream, state: &mut State) -> Option<&'static str> {
    if let Some(parent) = state.return_stack.last().copied() {
        if parent.nesting.is_none_or(|n| n == state.bracket_nesting) {
            state.tokenize = parent.to;
            state.return_stack.pop();
            if parent.to == Tokenize::MultiString {
                state.start_quote = '"';
            }
            return run(stream, state, parent.to);
        }
    }
    if stream.eat_space() {
        return None;
    }
    if stream.eat_char('(') {
        state.bracket_nesting += 1;
        return Some("punctuation");
    }
    if stream.eat_char(')') {
        state.bracket_nesting -= 1;
        return Some("punctuation");
    }
    if stream.match_re(re!(stream KEYWORDS)).is_some() {
        return Some("keyword");
    }
    if stream
        .match_re(re!(stream r"(?i)((0x[\da-f]+)|((\d+\.\d+|\d\.|\.\d+|\d+)(e[\+\-]?\d+)?))[ld]?([kmgtp]b)?"))
        .is_some()
    {
        return Some("number");
    }
    if stream.match_re(re!(stream OPERATORS)).is_some() {
        return Some("operator");
    }
    if stream.match_re(re!(stream BUILTINS)).is_some() {
        return Some("builtin");
    }
    if stream
        .match_re(re!(stream r"[\[\]{},;`\\\.]|@[({]"))
        .is_some()
    {
        return Some("punctuation");
    }
    if stream
        .match_re(re!(stream r"[A-Za-z\_][A-Za-z\-\_\d]*\b"))
        .is_some()
    {
        return Some("variable");
    }
    let ch = stream.next()?;
    match ch {
        '\'' => single_quote(stream, state),
        '$' => variable(stream, state),
        '"' => double_quote(stream, state),
        '<' if stream.eat_char('#') => {
            state.tokenize = Tokenize::Comment;
            comment(stream, state)
        }
        '#' => {
            stream.skip_to_end();
            Some("comment")
        }
        '@' => {
            let quote = stream.eat(|c| c == '"' || c == '\'');
            if let (Some(q), true) = (quote, stream.eol()) {
                state.tokenize = Tokenize::MultiString;
                state.start_quote = q;
                return multi_string(stream, state);
            }
            if stream.eol() {
                return Some("error");
            }
            if stream.peek().is_some_and(|c| c == '(' || c == '{') {
                return Some("punctuation");
            }
            if stream.peek().is_some_and(is_var_name) {
                return variable(stream, state);
            }
            Some("error")
        }
        _ => Some("error"),
    }
}

fn single_quote(stream: &mut Stream, state: &mut State) -> Option<&'static str> {
    while let Some(ch) = stream.next() {
        if ch == '\'' && !stream.eat_char('\'') {
            state.tokenize = Tokenize::Base;
            return Some("string");
        }
    }
    Some("error")
}

fn double_quote(stream: &mut Stream, state: &mut State) -> Option<&'static str> {
    while let Some(ch) = stream.peek() {
        if ch == '$' {
            state.tokenize = Tokenize::StringInterpolation;
            return Some("string");
        }
        stream.next();
        if ch == '`' {
            stream.next();
            continue;
        }
        if ch == '"' && !stream.eat_char('"') {
            state.tokenize = Tokenize::Base;
            return Some("string");
        }
    }
    Some("error")
}

fn interpolation(stream: &mut Stream, state: &mut State, parent: Tokenize) -> Option<&'static str> {
    if stream.match_str("$(", true, false) {
        state.return_stack.push(Return {
            nesting: Some(state.bracket_nesting),
            to: parent,
        });
        state.tokenize = Tokenize::Base;
        state.bracket_nesting += 1;
        return Some("punctuation");
    }
    stream.next();
    state.return_stack.push(Return {
        nesting: None,
        to: parent,
    });
    state.tokenize = Tokenize::Variable;
    variable(stream, state)
}

fn comment(stream: &mut Stream, state: &mut State) -> Option<&'static str> {
    let mut maybe_end = false;
    while let Some(ch) = stream.next() {
        if maybe_end && ch == '>' {
            state.tokenize = Tokenize::Base;
            break;
        }
        maybe_end = ch == '#';
    }
    Some("comment")
}

fn variable(stream: &mut Stream, state: &mut State) -> Option<&'static str> {
    let ch = stream.peek();
    if stream.eat_char('{') {
        state.tokenize = Tokenize::VariableWithBraces;
        return variable_with_braces(stream, state);
    }
    state.tokenize = Tokenize::Base;
    if ch.is_some_and(is_var_name) {
        stream.eat_while(is_var_name);
        return Some("variable");
    }
    Some("error")
}

fn variable_with_braces(stream: &mut Stream, state: &mut State) -> Option<&'static str> {
    while let Some(ch) = stream.next() {
        if ch == '}' {
            state.tokenize = Tokenize::Base;
            break;
        }
    }
    Some("variable")
}

fn multi_string(stream: &mut Stream, state: &mut State) -> Option<&'static str> {
    let quote = state.start_quote;
    let mut end = String::from(quote);
    end.push('@');
    if stream.sol() && stream.match_str(&end, true, false) {
        state.tokenize = Tokenize::Base;
    } else if quote == '"' {
        while !stream.eol() {
            let ch = stream.peek();
            if ch == Some('$') {
                state.tokenize = Tokenize::HereStringInterpolation;
                return Some("string");
            }
            stream.next();
            if ch == Some('`') {
                stream.next();
            }
        }
    } else {
        stream.skip_to_end();
    }
    Some("string")
}

impl Mode for PowerShell {
    type State = State;

    fn start(&self) -> State {
        State::default()
    }

    fn token(&self, stream: &mut Stream, state: &mut State) -> Option<&'static str> {
        run(stream, state, state.tokenize)
    }
}
