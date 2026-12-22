// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! SAS, ported from CodeMirror's `sas.js`. Its word table is copied from the original; the
//! original's upper-case entries are left out, since words are looked up in lower case and
//! never matched them.

use super::{is_word, re, test, Mode, Stream};

pub(crate) struct Sas;

// Where a word of the table is a keyword, one bit each, so that a word can
// have several.
const IN_DATA_STEP: u8 = 1;
const IN_PROC: u8 = 2;
const IN_MACRO: u8 = 4;
const ALL: u8 = 8;

#[derive(Default, Clone)]
pub(crate) struct State {
    in_data_step: bool,
    in_proc: bool,
    in_macro: bool,
    next_word: bool,
    continue_string: Option<char>,
    continue_comment: bool,
}

/// A word's style and the states it counts in.
fn word_of(w: &str) -> Option<(&'static str, u8)> {
    match w {
        "%do" => Some(("def", 4)),
        "%do;" => Some(("def", 4)),
        "%else" => Some(("def", 4)),
        "%else;" => Some(("def", 4)),
        "%end" => Some(("def", 4)),
        "%end;" => Some(("def", 4)),
        "%eval" => Some(("def", 8)),
        "%global" => Some(("def", 8)),
        "%if" => Some(("def", 4)),
        "%let" => Some(("def", 8)),
        "%macro" => Some(("builtin", 8)),
        "%mend" => Some(("builtin", 8)),
        "%put" => Some(("def", 8)),
        "%sysfunc" => Some(("def", 8)),
        "%then" => Some(("def", 4)),
        "&sysbuffr" => Some(("variable", 8)),
        "&syscc" => Some(("variable", 8)),
        "&syscharwidth" => Some(("variable", 8)),
        "&syscmd" => Some(("variable", 8)),
        "&sysdate" => Some(("variable", 8)),
        "&sysdate9" => Some(("variable", 8)),
        "&sysday" => Some(("variable", 8)),
        "&sysdevic" => Some(("variable", 8)),
        "&sysdmg" => Some(("variable", 8)),
        "&sysdsn" => Some(("variable", 8)),
        "&sysencoding" => Some(("variable", 8)),
        "&sysenv" => Some(("variable", 8)),
        "&syserr" => Some(("variable", 8)),
        "&syserrortext" => Some(("variable", 8)),
        "&sysfilrc" => Some(("variable", 8)),
        "&syshostname" => Some(("variable", 8)),
        "&sysindex" => Some(("variable", 8)),
        "&sysinfo" => Some(("variable", 8)),
        "&sysjobid" => Some(("variable", 8)),
        "&syslast" => Some(("variable", 8)),
        "&syslckrc" => Some(("variable", 8)),
        "&syslibrc" => Some(("variable", 8)),
        "&syslogapplname" => Some(("variable", 8)),
        "&sysmacroname" => Some(("variable", 8)),
        "&sysmenv" => Some(("variable", 8)),
        "&sysmsg" => Some(("variable", 8)),
        "&sysncpu" => Some(("variable", 8)),
        "&sysodspath" => Some(("variable", 8)),
        "&sysparm" => Some(("variable", 8)),
        "&syspbuff" => Some(("variable", 8)),
        "&sysprocessid" => Some(("variable", 8)),
        "&sysprocessname" => Some(("variable", 8)),
        "&sysprocname" => Some(("variable", 8)),
        "&sysrc" => Some(("variable", 8)),
        "&sysscp" => Some(("variable", 8)),
        "&sysscpl" => Some(("variable", 8)),
        "&syssite" => Some(("variable", 8)),
        "&sysstartid" => Some(("variable", 8)),
        "&sysstartname" => Some(("variable", 8)),
        "&systcpiphostname" => Some(("variable", 8)),
        "&systime" => Some(("variable", 8)),
        "&sysuserid" => Some(("variable", 8)),
        "&sysver" => Some(("variable", 8)),
        "&sysvlong" => Some(("variable", 8)),
        "&sysvlong4" => Some(("variable", 8)),
        "&syswarningtext" => Some(("variable", 8)),
        "10" => Some(("def", 3)),
        "25" => Some(("def", 3)),
        "5" => Some(("def", 3)),
        "50" => Some(("def", 3)),
        "75" => Some(("def", 3)),
        "90" => Some(("def", 3)),
        "95" => Some(("def", 3)),
        "99)" => Some(("def", 3)),
        "_all_" => Some(("def", 3)),
        "_character_" => Some(("def", 3)),
        "_cmd_" => Some(("def", 3)),
        "_error_" => Some(("def", 1)),
        "_freq_" => Some(("def", 3)),
        "_i_" => Some(("def", 3)),
        "_infile_" => Some(("def", 3)),
        "_last_" => Some(("def", 3)),
        "_msg_" => Some(("def", 3)),
        "_n_" => Some(("def", 1)),
        "_null_" => Some(("def", 3)),
        "_numeric_" => Some(("def", 3)),
        "_temporary_" => Some(("def", 3)),
        "_type_" => Some(("def", 3)),
        "abort" => Some(("def", 3)),
        "abs" => Some(("def", 3)),
        "addr" => Some(("def", 3)),
        "adjrsq" => Some(("def", 3)),
        "airy" => Some(("def", 3)),
        "alpha" => Some(("def", 3)),
        "alter" => Some(("def", 3)),
        "altlog" => Some(("def", 3)),
        "altprint" => Some(("def", 3)),
        "and" => Some(("operator", 3)),
        "arcos" => Some(("def", 3)),
        "array" => Some(("def", 3)),
        "arsin" => Some(("def", 3)),
        "as" => Some(("def", 3)),
        "atan" => Some(("def", 3)),
        "attrc" => Some(("def", 3)),
        "attrib" => Some(("def", 3)),
        "attrn" => Some(("def", 3)),
        "authserver" => Some(("def", 3)),
        "autoexec" => Some(("def", 3)),
        "awscontrol" => Some(("def", 3)),
        "awsdef" => Some(("def", 3)),
        "awsmenu" => Some(("def", 3)),
        "awsmenumerge" => Some(("def", 3)),
        "awstitle" => Some(("def", 3)),
        "backward" => Some(("def", 3)),
        "band" => Some(("def", 3)),
        "base" => Some(("def", 3)),
        "betainv" => Some(("def", 3)),
        "between" => Some(("def", 3)),
        "blocksize" => Some(("def", 3)),
        "blshift" => Some(("def", 3)),
        "bnot" => Some(("def", 3)),
        "bor" => Some(("def", 3)),
        "brshift" => Some(("def", 3)),
        "bufno" => Some(("def", 3)),
        "bufsize" => Some(("def", 3)),
        "bxor" => Some(("def", 3)),
        "by" => Some(("def", 3)),
        "byerr" => Some(("def", 3)),
        "byline" => Some(("def", 3)),
        "byte" => Some(("def", 3)),
        "calculated" => Some(("def", 3)),
        "call" => Some(("def", 3)),
        "cancel" => Some(("def", 1)),
        "cards" => Some(("def", 3)),
        "cards4" => Some(("def", 3)),
        "catcache" => Some(("def", 3)),
        "cbufno" => Some(("def", 3)),
        "cdf" => Some(("def", 3)),
        "ceil" => Some(("def", 3)),
        "center" => Some(("def", 3)),
        "cexist" => Some(("def", 3)),
        "change" => Some(("def", 3)),
        "chisq" => Some(("def", 3)),
        "cinv" => Some(("def", 3)),
        "class" => Some(("def", 3)),
        "cleanup" => Some(("def", 3)),
        "close" => Some(("def", 3)),
        "cnonct" => Some(("def", 3)),
        "cntllev" => Some(("def", 3)),
        "coalesce" => Some(("def", 3)),
        "codegen" => Some(("def", 3)),
        "col" => Some(("def", 3)),
        "collate" => Some(("def", 3)),
        "collin" => Some(("def", 3)),
        "column" => Some(("def", 3)),
        "comamid" => Some(("def", 3)),
        "comaux1" => Some(("def", 3)),
        "comaux2" => Some(("def", 3)),
        "comdef" => Some(("def", 3)),
        "compbl" => Some(("def", 3)),
        "compound" => Some(("def", 3)),
        "compress" => Some(("def", 3)),
        "config" => Some(("def", 3)),
        "continue" => Some(("def", 3)),
        "convert" => Some(("def", 3)),
        "cos" => Some(("def", 3)),
        "cosh" => Some(("def", 3)),
        "cpuid" => Some(("def", 3)),
        "create" => Some(("def", 3)),
        "cross" => Some(("def", 3)),
        "crosstab" => Some(("def", 3)),
        "css" => Some(("def", 3)),
        "curobs" => Some(("def", 3)),
        "cv" => Some(("def", 3)),
        "daccdb" => Some(("def", 3)),
        "daccdbsl" => Some(("def", 3)),
        "daccsl" => Some(("def", 3)),
        "daccsyd" => Some(("def", 3)),
        "dacctab" => Some(("def", 3)),
        "dairy" => Some(("def", 3)),
        "data" => Some(("def", 2)),
        "datalines" => Some(("def", 3)),
        "datalines4" => Some(("def", 3)),
        "datejul" => Some(("def", 3)),
        "datepart" => Some(("def", 3)),
        "datetime" => Some(("def", 3)),
        "day" => Some(("def", 3)),
        "dbcslang" => Some(("def", 3)),
        "dbcstype" => Some(("def", 3)),
        "dclose" => Some(("def", 3)),
        "ddfm" => Some(("def", 3)),
        "ddm" => Some(("def", 3)),
        "debug" => Some(("def", 1)),
        "delete" => Some(("def", 3)),
        "delimiter" => Some(("def", 3)),
        "depdb" => Some(("def", 3)),
        "depdbsl" => Some(("def", 3)),
        "depsl" => Some(("def", 3)),
        "depsyd" => Some(("def", 3)),
        "deptab" => Some(("def", 3)),
        "dequote" => Some(("def", 3)),
        "descending" => Some(("def", 3)),
        "descript" => Some(("def", 3)),
        "design=" => Some(("def", 3)),
        "device" => Some(("def", 3)),
        "dflang" => Some(("def", 3)),
        "dhms" => Some(("def", 3)),
        "dif" => Some(("def", 3)),
        "digamma" => Some(("def", 3)),
        "dim" => Some(("def", 3)),
        "dinfo" => Some(("def", 3)),
        "display" => Some(("def", 3)),
        "distinct" => Some(("def", 3)),
        "dkricond" => Some(("def", 3)),
        "dkrocond" => Some(("def", 3)),
        "dlm" => Some(("def", 3)),
        "dnum" => Some(("def", 3)),
        "do" => Some(("def", 3)),
        "do;" => Some(("def", 1)),
        "dopen" => Some(("def", 3)),
        "doptname" => Some(("def", 3)),
        "doptnum" => Some(("def", 3)),
        "dread" => Some(("def", 3)),
        "drop" => Some(("def", 3)),
        "dropnote" => Some(("def", 3)),
        "dsname" => Some(("def", 3)),
        "dsnferr" => Some(("def", 3)),
        "echo" => Some(("def", 3)),
        "else" => Some(("def", 3)),
        "emaildlg" => Some(("def", 3)),
        "emailid" => Some(("def", 3)),
        "emailpw" => Some(("def", 3)),
        "emailserver" => Some(("def", 3)),
        "emailsys" => Some(("def", 3)),
        "encrypt" => Some(("def", 3)),
        "end" => Some(("def", 3)),
        "end;" => Some(("def", 1)),
        "endsas" => Some(("def", 3)),
        "engine" => Some(("def", 3)),
        "eof" => Some(("def", 3)),
        "eov" => Some(("def", 3)),
        "erf" => Some(("def", 3)),
        "erfc" => Some(("def", 3)),
        "error" => Some(("def", 3)),
        "errorcheck" => Some(("def", 3)),
        "errors" => Some(("def", 3)),
        "exist" => Some(("def", 3)),
        "exp" => Some(("def", 3)),
        "fappend" => Some(("def", 3)),
        "fclose" => Some(("def", 3)),
        "fcol" => Some(("def", 3)),
        "fdelete" => Some(("def", 3)),
        "feedback" => Some(("def", 3)),
        "fetch" => Some(("def", 3)),
        "fetchobs" => Some(("def", 3)),
        "fexist" => Some(("def", 3)),
        "fget" => Some(("def", 3)),
        "file" => Some(("def", 3)),
        "fileclose" => Some(("def", 3)),
        "fileexist" => Some(("def", 3)),
        "filefmt" => Some(("def", 3)),
        "filename" => Some(("def", 3)),
        "fileref" => Some(("def", 3)),
        "filevar" => Some(("def", 1)),
        "finfo" => Some(("def", 1)),
        "finv" => Some(("def", 1)),
        "fipname" => Some(("def", 1)),
        "fipnamel" => Some(("def", 1)),
        "fipstate" => Some(("def", 1)),
        "first" => Some(("def", 1)),
        "firstobs" => Some(("def", 1)),
        "floor" => Some(("def", 1)),
        "fmterr" => Some(("def", 3)),
        "fmtsearch" => Some(("def", 3)),
        "fnonct" => Some(("def", 3)),
        "fnote" => Some(("def", 3)),
        "font" => Some(("def", 3)),
        "fontalias" => Some(("def", 3)),
        "footnote" => Some(("def", 8)),
        "fopen" => Some(("def", 3)),
        "foptname" => Some(("def", 3)),
        "foptnum" => Some(("def", 3)),
        "for" => Some(("def", 1)),
        "force" => Some(("def", 3)),
        "format" => Some(("def", 1)),
        "formatted" => Some(("def", 3)),
        "formchar" => Some(("def", 3)),
        "formdelim" => Some(("def", 3)),
        "formdlim" => Some(("def", 3)),
        "forward" => Some(("def", 3)),
        "fpoint" => Some(("def", 3)),
        "fpos" => Some(("def", 3)),
        "fput" => Some(("def", 3)),
        "fread" => Some(("def", 3)),
        "frewind" => Some(("def", 3)),
        "frlen" => Some(("def", 3)),
        "from" => Some(("def", 3)),
        "fsep" => Some(("def", 3)),
        "fuzz" => Some(("def", 3)),
        "fwrite" => Some(("def", 3)),
        "gaminv" => Some(("def", 3)),
        "gamma" => Some(("def", 3)),
        "getoption" => Some(("def", 3)),
        "getvarc" => Some(("def", 3)),
        "getvarn" => Some(("def", 3)),
        "go" => Some(("def", 3)),
        "goto" => Some(("def", 3)),
        "group" => Some(("def", 3)),
        "gwindow" => Some(("def", 3)),
        "hbar" => Some(("def", 3)),
        "hbound" => Some(("def", 3)),
        "helpenv" => Some(("def", 3)),
        "helploc" => Some(("def", 3)),
        "hms" => Some(("def", 3)),
        "honorappearance" => Some(("def", 3)),
        "hosthelp" => Some(("def", 3)),
        "hostprint" => Some(("def", 3)),
        "hour" => Some(("def", 3)),
        "hpct" => Some(("def", 3)),
        "html" => Some(("def", 3)),
        "hvar" => Some(("def", 3)),
        "ibessel" => Some(("def", 3)),
        "ibr" => Some(("def", 3)),
        "id" => Some(("def", 3)),
        "if" => Some(("def", 3)),
        "index" => Some(("def", 3)),
        "indexc" => Some(("def", 3)),
        "indexw" => Some(("def", 3)),
        "initcmd" => Some(("def", 3)),
        "initstmt" => Some(("def", 3)),
        "inner" => Some(("def", 3)),
        "input" => Some(("def", 3)),
        "inputc" => Some(("def", 3)),
        "inputn" => Some(("def", 3)),
        "inr" => Some(("def", 3)),
        "insert" => Some(("def", 3)),
        "int" => Some(("def", 3)),
        "intck" => Some(("def", 3)),
        "intnx" => Some(("def", 3)),
        "into" => Some(("def", 3)),
        "intrr" => Some(("def", 3)),
        "invaliddata" => Some(("def", 3)),
        "irr" => Some(("def", 3)),
        "is" => Some(("def", 3)),
        "jbessel" => Some(("def", 3)),
        "join" => Some(("def", 3)),
        "juldate" => Some(("def", 3)),
        "keep" => Some(("def", 3)),
        "kentb" => Some(("def", 3)),
        "kurtosis" => Some(("def", 3)),
        "label" => Some(("def", 3)),
        "lag" => Some(("def", 3)),
        "last" => Some(("def", 3)),
        "lbound" => Some(("def", 3)),
        "leave" => Some(("def", 3)),
        "left" => Some(("def", 3)),
        "length" => Some(("def", 3)),
        "levels" => Some(("def", 3)),
        "lgamma" => Some(("def", 3)),
        "lib" => Some(("def", 3)),
        "libname" => Some(("def", 8)),
        "library" => Some(("def", 3)),
        "libref" => Some(("def", 3)),
        "line" => Some(("def", 3)),
        "linesize" => Some(("def", 3)),
        "link" => Some(("def", 3)),
        "list" => Some(("def", 3)),
        "log" => Some(("def", 3)),
        "log10" => Some(("def", 3)),
        "log2" => Some(("def", 3)),
        "logpdf" => Some(("def", 3)),
        "logpmf" => Some(("def", 3)),
        "logsdf" => Some(("def", 3)),
        "lostcard" => Some(("def", 3)),
        "lowcase" => Some(("def", 3)),
        "lrecl" => Some(("def", 3)),
        "ls" => Some(("def", 3)),
        "macro" => Some(("def", 3)),
        "macrogen" => Some(("def", 3)),
        "maps" => Some(("def", 3)),
        "mautosource" => Some(("def", 3)),
        "max" => Some(("def", 3)),
        "maxdec" => Some(("def", 3)),
        "maxr" => Some(("def", 3)),
        "mdy" => Some(("def", 3)),
        "mean" => Some(("def", 3)),
        "measures" => Some(("def", 3)),
        "median" => Some(("def", 3)),
        "memtype" => Some(("def", 3)),
        "merge" => Some(("def", 3)),
        "merror" => Some(("def", 3)),
        "min" => Some(("def", 3)),
        "minute" => Some(("def", 3)),
        "missing" => Some(("def", 3)),
        "missover" => Some(("def", 3)),
        "mlogic" => Some(("def", 3)),
        "mod" => Some(("def", 3)),
        "mode" => Some(("def", 3)),
        "model" => Some(("def", 3)),
        "modify" => Some(("def", 3)),
        "month" => Some(("def", 3)),
        "mopen" => Some(("def", 3)),
        "mort" => Some(("def", 3)),
        "mprint" => Some(("def", 3)),
        "mrecall" => Some(("def", 3)),
        "msglevel" => Some(("def", 3)),
        "msymtabmax" => Some(("def", 3)),
        "mvarsize" => Some(("def", 3)),
        "myy" => Some(("def", 3)),
        "n" => Some(("def", 3)),
        "nest" => Some(("def", 3)),
        "nesting" => Some(("def", 1)),
        "netpv" => Some(("def", 3)),
        "new" => Some(("def", 3)),
        "news" => Some(("def", 3)),
        "nmiss" => Some(("def", 3)),
        "no" => Some(("def", 3)),
        "nobatch" => Some(("def", 3)),
        "nobs" => Some(("def", 3)),
        "nocaps" => Some(("def", 3)),
        "nocardimage" => Some(("def", 3)),
        "nocenter" => Some(("def", 3)),
        "nocharcode" => Some(("def", 3)),
        "nocmdmac" => Some(("def", 3)),
        "nocol" => Some(("def", 3)),
        "nocum" => Some(("def", 3)),
        "nodate" => Some(("def", 3)),
        "nodbcs" => Some(("def", 3)),
        "nodetails" => Some(("def", 3)),
        "nodmr" => Some(("def", 3)),
        "nodms" => Some(("def", 3)),
        "nodmsbatch" => Some(("def", 3)),
        "nodup" => Some(("def", 3)),
        "nodupkey" => Some(("def", 3)),
        "noduplicates" => Some(("def", 3)),
        "noechoauto" => Some(("def", 3)),
        "noequals" => Some(("def", 3)),
        "noerrorabend" => Some(("def", 3)),
        "noexitwindows" => Some(("def", 3)),
        "nofullstimer" => Some(("def", 3)),
        "noicon" => Some(("def", 3)),
        "noimplmac" => Some(("def", 3)),
        "noint" => Some(("def", 3)),
        "nolist" => Some(("def", 3)),
        "noloadlist" => Some(("def", 3)),
        "nomiss" => Some(("def", 3)),
        "nomlogic" => Some(("def", 3)),
        "nomprint" => Some(("def", 3)),
        "nomrecall" => Some(("def", 3)),
        "nomsgcase" => Some(("def", 3)),
        "nomstored" => Some(("def", 3)),
        "nomultenvappl" => Some(("def", 3)),
        "nonotes" => Some(("def", 3)),
        "nonumber" => Some(("def", 3)),
        "noobs" => Some(("def", 3)),
        "noovp" => Some(("def", 3)),
        "nopad" => Some(("def", 3)),
        "nopercent" => Some(("def", 3)),
        "noprint" => Some(("def", 3)),
        "noprintinit" => Some(("def", 3)),
        "normal" => Some(("def", 3)),
        "norow" => Some(("def", 3)),
        "norsasuser" => Some(("def", 3)),
        "nosetinit" => Some(("def", 3)),
        "nosource2" => Some(("def", 8)),
        "nosplash" => Some(("def", 3)),
        "nosymbolgen" => Some(("def", 3)),
        "not" => Some(("operator", 3)),
        "note" => Some(("def", 3)),
        "notes" => Some(("def", 3)),
        "notitle" => Some(("def", 3)),
        "notitles" => Some(("def", 3)),
        "notsorted" => Some(("def", 3)),
        "noverbose" => Some(("def", 3)),
        "noxsync" => Some(("def", 3)),
        "noxwait" => Some(("def", 3)),
        "npv" => Some(("def", 3)),
        "null" => Some(("def", 3)),
        "number" => Some(("def", 3)),
        "numkeys" => Some(("def", 3)),
        "nummousekeys" => Some(("def", 3)),
        "nway" => Some(("def", 3)),
        "obs" => Some(("def", 3)),
        "ods" => Some(("def", 8)),
        "on" => Some(("def", 3)),
        "open" => Some(("def", 3)),
        "option" => Some(("builtin", 8)),
        "options" => Some(("builtin", 8)),
        "order" => Some(("def", 3)),
        "ordinal" => Some(("def", 3)),
        "otherwise" => Some(("def", 3)),
        "out" => Some(("def", 3)),
        "outer" => Some(("def", 3)),
        "outp=" => Some(("def", 3)),
        "output" => Some(("def", 3)),
        "over" => Some(("def", 3)),
        "ovp" => Some(("def", 3)),
        "p(1" => Some(("def", 3)),
        "pad" => Some(("def", 3)),
        "pad2" => Some(("def", 3)),
        "page" => Some(("def", 8)),
        "pageno" => Some(("def", 8)),
        "pagesize" => Some(("def", 8)),
        "paired" => Some(("def", 3)),
        "parm" => Some(("def", 3)),
        "parmcards" => Some(("def", 3)),
        "path" => Some(("def", 3)),
        "pathdll" => Some(("def", 3)),
        "pathname" => Some(("def", 3)),
        "pdf" => Some(("def", 3)),
        "peek" => Some(("def", 3)),
        "peekc" => Some(("def", 3)),
        "pfkey" => Some(("def", 3)),
        "pgm" => Some(("def", 1)),
        "pmf" => Some(("def", 3)),
        "point" => Some(("def", 3)),
        "poisson" => Some(("def", 3)),
        "poke" => Some(("def", 3)),
        "position" => Some(("def", 3)),
        "printer" => Some(("def", 3)),
        "probbeta" => Some(("def", 3)),
        "probbnml" => Some(("def", 3)),
        "probchi" => Some(("def", 3)),
        "probf" => Some(("def", 3)),
        "probgam" => Some(("def", 3)),
        "probhypr" => Some(("def", 3)),
        "probit" => Some(("def", 3)),
        "probnegb" => Some(("def", 3)),
        "probnorm" => Some(("def", 3)),
        "probsig" => Some(("def", 3)),
        "probt" => Some(("def", 3)),
        "proc" => Some(("builtin", 8)),
        "procleave" => Some(("def", 3)),
        "prt" => Some(("def", 3)),
        "ps" => Some(("def", 3)),
        "put" => Some(("def", 1)),
        "putc" => Some(("def", 1)),
        "putn" => Some(("def", 1)),
        "pw" => Some(("def", 3)),
        "pwreq" => Some(("def", 3)),
        "qtr" => Some(("def", 3)),
        "quit;" => Some(("builtin", 8)),
        "quote" => Some(("def", 3)),
        "r" => Some(("def", 3)),
        "ranbin" => Some(("def", 3)),
        "rancau" => Some(("def", 3)),
        "random" => Some(("def", 3)),
        "ranexp" => Some(("def", 3)),
        "rangam" => Some(("def", 3)),
        "range" => Some(("def", 3)),
        "ranks" => Some(("def", 3)),
        "rannor" => Some(("def", 3)),
        "ranpoi" => Some(("def", 3)),
        "rantbl" => Some(("def", 3)),
        "rantri" => Some(("def", 3)),
        "ranuni" => Some(("def", 3)),
        "rcorr" => Some(("def", 3)),
        "read" => Some(("def", 3)),
        "recfm" => Some(("def", 3)),
        "register" => Some(("def", 3)),
        "regr" => Some(("def", 3)),
        "remote" => Some(("def", 3)),
        "remove" => Some(("def", 3)),
        "rename" => Some(("def", 3)),
        "repeat" => Some(("def", 3)),
        "repeated" => Some(("def", 3)),
        "replace" => Some(("def", 3)),
        "resolve" => Some(("def", 3)),
        "retain" => Some(("def", 3)),
        "return" => Some(("def", 3)),
        "reuse" => Some(("def", 3)),
        "reverse" => Some(("def", 3)),
        "rewind" => Some(("def", 3)),
        "right" => Some(("def", 3)),
        "round" => Some(("def", 3)),
        "rsquare" => Some(("def", 3)),
        "rtf" => Some(("def", 3)),
        "rtrace" => Some(("def", 3)),
        "rtraceloc" => Some(("def", 3)),
        "run" => Some(("builtin", 1)),
        "run;" => Some(("builtin", 8)),
        "s" => Some(("def", 3)),
        "s2" => Some(("def", 3)),
        "samploc" => Some(("def", 3)),
        "sasautos" => Some(("def", 3)),
        "sascontrol" => Some(("def", 3)),
        "sasfrscr" => Some(("def", 3)),
        "sasmsg" => Some(("def", 3)),
        "sasmstore" => Some(("def", 3)),
        "sasscript" => Some(("def", 3)),
        "sasuser" => Some(("def", 3)),
        "saving" => Some(("def", 3)),
        "scan" => Some(("def", 3)),
        "sdf" => Some(("def", 3)),
        "second" => Some(("def", 3)),
        "select" => Some(("def", 3)),
        "selection" => Some(("def", 3)),
        "separated" => Some(("def", 3)),
        "seq" => Some(("def", 3)),
        "serror" => Some(("def", 3)),
        "set" => Some(("def", 3)),
        "setcomm" => Some(("def", 3)),
        "setot" => Some(("def", 3)),
        "sign" => Some(("def", 3)),
        "simple" => Some(("def", 3)),
        "sin" => Some(("def", 3)),
        "sinh" => Some(("def", 3)),
        "siteinfo" => Some(("def", 3)),
        "skewness" => Some(("def", 3)),
        "skip" => Some(("def", 3)),
        "sle" => Some(("def", 3)),
        "sls" => Some(("def", 3)),
        "sortedby" => Some(("def", 3)),
        "sortpgm" => Some(("def", 3)),
        "sortseq" => Some(("def", 3)),
        "sortsize" => Some(("def", 3)),
        "soundex" => Some(("def", 3)),
        "source" => Some(("def", 1)),
        "source2" => Some(("def", 8)),
        "spedis" => Some(("def", 3)),
        "splashlocation" => Some(("def", 3)),
        "split" => Some(("def", 3)),
        "spool" => Some(("def", 3)),
        "sqrt" => Some(("def", 3)),
        "stack" => Some(("def", 1)),
        "start" => Some(("def", 3)),
        "std" => Some(("def", 3)),
        "stderr" => Some(("def", 3)),
        "stdin" => Some(("def", 3)),
        "stfips" => Some(("def", 3)),
        "stimer" => Some(("def", 3)),
        "stname" => Some(("def", 3)),
        "stnamel" => Some(("def", 3)),
        "stop" => Some(("def", 3)),
        "stopover" => Some(("def", 3)),
        "sub" => Some(("def", 3)),
        "subgroup" => Some(("def", 3)),
        "subpopn" => Some(("def", 3)),
        "substr" => Some(("def", 3)),
        "sum" => Some(("def", 3)),
        "sumwgt" => Some(("def", 3)),
        "symbol" => Some(("def", 3)),
        "symbolgen" => Some(("def", 3)),
        "symget" => Some(("def", 3)),
        "symput" => Some(("def", 3)),
        "sysget" => Some(("def", 3)),
        "sysin" => Some(("def", 3)),
        "sysleave" => Some(("def", 3)),
        "sysmsg" => Some(("def", 3)),
        "sysparm" => Some(("def", 3)),
        "sysprint" => Some(("def", 3)),
        "sysprintfont" => Some(("def", 3)),
        "sysprod" => Some(("def", 3)),
        "sysrc" => Some(("def", 3)),
        "system" => Some(("def", 3)),
        "t" => Some(("def", 3)),
        "table" => Some(("def", 3)),
        "tables" => Some(("def", 3)),
        "tan" => Some(("def", 3)),
        "tanh" => Some(("def", 3)),
        "tapeclose" => Some(("def", 3)),
        "tbufsize" => Some(("def", 3)),
        "terminal" => Some(("def", 3)),
        "test" => Some(("def", 3)),
        "then" => Some(("def", 3)),
        "timepart" => Some(("def", 3)),
        "tinv" => Some(("def", 3)),
        "title" => Some(("def", 8)),
        "tnonct" => Some(("def", 3)),
        "to" => Some(("def", 3)),
        "today" => Some(("def", 3)),
        "tol" => Some(("def", 3)),
        "tooldef" => Some(("def", 3)),
        "totper" => Some(("def", 3)),
        "transformout" => Some(("def", 3)),
        "translate" => Some(("def", 3)),
        "trantab" => Some(("def", 3)),
        "tranwrd" => Some(("def", 3)),
        "trigamma" => Some(("def", 3)),
        "trim" => Some(("def", 3)),
        "trimn" => Some(("def", 3)),
        "trunc" => Some(("def", 3)),
        "truncover" => Some(("def", 3)),
        "type" => Some(("def", 3)),
        "unformatted" => Some(("def", 3)),
        "uniform" => Some(("def", 3)),
        "union" => Some(("def", 3)),
        "until" => Some(("def", 3)),
        "upcase" => Some(("def", 3)),
        "update" => Some(("def", 3)),
        "user" => Some(("def", 3)),
        "usericon" => Some(("def", 3)),
        "uss" => Some(("def", 3)),
        "validate" => Some(("def", 3)),
        "value" => Some(("def", 3)),
        "var" => Some(("def", 3)),
        "varfmt" => Some(("def", 1)),
        "varinfmt" => Some(("def", 1)),
        "varlabel" => Some(("def", 1)),
        "varlen" => Some(("def", 1)),
        "varname" => Some(("def", 1)),
        "varnum" => Some(("def", 1)),
        "varray" => Some(("def", 1)),
        "varrayx" => Some(("def", 1)),
        "vartype" => Some(("def", 1)),
        "verify" => Some(("def", 1)),
        "vformat" => Some(("def", 1)),
        "vformatd" => Some(("def", 1)),
        "vformatdx" => Some(("def", 1)),
        "vformatn" => Some(("def", 1)),
        "vformatnx" => Some(("def", 1)),
        "vformatw" => Some(("def", 1)),
        "vformatwx" => Some(("def", 1)),
        "vformatx" => Some(("def", 1)),
        "view" => Some(("def", 1)),
        "vinarray" => Some(("def", 1)),
        "vinarrayx" => Some(("def", 1)),
        "vinformat" => Some(("def", 1)),
        "vinformatd" => Some(("def", 1)),
        "vinformatdx" => Some(("def", 1)),
        "vinformatn" => Some(("def", 1)),
        "vinformatnx" => Some(("def", 1)),
        "vinformatw" => Some(("def", 1)),
        "vinformatwx" => Some(("def", 1)),
        "vinformatx" => Some(("def", 1)),
        "vlabel" => Some(("def", 1)),
        "vlabelx" => Some(("def", 1)),
        "vlength" => Some(("def", 1)),
        "vlengthx" => Some(("def", 1)),
        "vname" => Some(("def", 1)),
        "vnamex" => Some(("def", 1)),
        "vnferr" => Some(("def", 1)),
        "vtype" => Some(("def", 1)),
        "vtypex" => Some(("def", 1)),
        "weekday" => Some(("def", 1)),
        "weight" => Some(("def", 3)),
        "when" => Some(("def", 3)),
        "where" => Some(("def", 3)),
        "while" => Some(("def", 3)),
        "wincharset" => Some(("def", 3)),
        "window" => Some(("def", 3)),
        "work" => Some(("def", 3)),
        "workinit" => Some(("def", 3)),
        "workterm" => Some(("def", 3)),
        "write" => Some(("def", 3)),
        "wsum" => Some(("def", 3)),
        "xsync" => Some(("def", 3)),
        "xwait" => Some(("def", 3)),
        "yearcutoff" => Some(("def", 3)),
        "yes" => Some(("def", 3)),
        "yyq" => Some(("def", 3)),
        "zipfips" => Some(("def", 1)),
        "zipname" => Some(("def", 1)),
        "zipnamel" => Some(("def", 1)),
        "zipstate" => Some(("def", 1)),
        _ => None,
    }
}

fn eat_word(stream: &mut Stream) {
    stream.eat_while(is_word);
}

fn tokenize(stream: &mut Stream, state: &mut State) -> Option<&'static str> {
    let ch = stream.next()?;
    if ch == '/' && stream.eat_char('*') {
        state.continue_comment = true;
        return Some("comment");
    }
    if state.continue_comment {
        if ch == '*' && stream.peek() == Some('/') {
            stream.next();
            state.continue_comment = false;
        } else if stream.skip_to('*') {
            stream.next();
            if stream.eat_char('/') {
                state.continue_comment = false;
            }
        } else {
            stream.skip_to_end();
        }
        return Some("comment");
    }
    if ch == '*' && stream.column() == stream.indentation() {
        stream.skip_to_end();
        return Some("comment");
    }
    let next = stream.peek();
    let pair: String = std::iter::once(ch).chain(next).collect();
    if (ch == '"' || ch == '\'') && state.continue_string.is_none() {
        state.continue_string = Some(ch);
        return Some("string");
    }
    if let Some(q) = state.continue_string {
        if q == ch {
            state.continue_string = None;
        } else if stream.skip_to(q) {
            stream.next();
            state.continue_string = None;
        } else {
            stream.skip_to_end();
        }
        return Some("string");
    }
    if ch.is_ascii_digit() || ch == '.' {
        if ch == '.' {
            stream.match_re(re!(stream r"[0-9]+([eE][\-+]?[0-9]+)?"));
        } else if ch == '0' {
            if stream.match_re(re!(stream r"[xX][0-9a-fA-F]+")).is_none() {
                stream.match_re(re!(stream r"0[0-7]+"));
            }
        } else {
            stream.match_re(re!(stream r"[0-9]*\.?[0-9]*([eE][\-+]?[0-9]+)?"));
        }
        return Some("number");
    }
    if matches!(pair.as_str(), "<=" | ">=" | "!=" | "<>") {
        stream.next();
        return Some("operator");
    }
    if matches!(
        pair.as_str(),
        "eq" | "lt" | "le" | "gt" | "ge" | "in" | "ne" | "or"
    ) {
        stream.next();
        if stream.peek() == Some(' ') {
            return Some("operator");
        }
    } else if "=(:),{}.*<>+-/^[]".contains(ch) {
        return Some("operator");
    }
    let mut word = String::from(ch);
    if let Some(m) = stream.match_re(re!(stream r"[%&;\w]+")) {
        word.push_str(m.get(0).map_or("", |g| g.as_str()));
        if word.contains('&') {
            return Some("variable");
        }
    }
    if state.next_word {
        stream.match_re(re!(stream r"[\w]+"));
        if stream.peek() == Some('.') {
            stream.skip_to(' ');
        }
        state.next_word = false;
        return Some("variableName.special");
    }
    let word = word.to_lowercase();
    let entry = word_of(&word);
    if state.in_data_step {
        if word == "run;" || stream.match_re(re!(stream r"run\s;")).is_some() {
            state.in_data_step = false;
            return Some("builtin");
        }
        if stream.next() == Some('.') {
            return Some(if stream.peek().is_some_and(is_word) {
                "variableName.special"
            } else {
                "variable"
            });
        }
        if let Some((style, mask)) = entry {
            if mask & (IN_DATA_STEP | ALL) != 0 {
                stream.pos = stream.start;
                for _ in 0..word.chars().count() {
                    stream.next();
                }
                return Some(style);
            }
        }
    }
    if state.in_proc {
        if word == "run;" || word == "quit;" {
            state.in_proc = false;
            return Some("builtin");
        }
        if let Some((style, mask)) = entry {
            if mask & (IN_PROC | ALL) != 0 {
                eat_word(stream);
                return Some(style);
            }
        }
    }
    if state.in_macro {
        if word == "%mend" {
            if stream.peek() == Some(';') {
                stream.next();
            }
            state.in_macro = false;
            return Some("builtin");
        }
        if let Some((style, mask)) = entry {
            if mask & (IN_MACRO | ALL) != 0 {
                eat_word(stream);
                return Some(style);
            }
        }
        return Some("atom");
    }
    let (style, mask) = entry?;
    stream.backup(1);
    eat_word(stream);
    if word == "data" && stream.peek() != Some('=') {
        state.in_data_step = true;
        state.next_word = true;
        return Some("builtin");
    }
    if word == "proc" {
        state.in_proc = true;
        state.next_word = true;
        return Some("builtin");
    }
    if word == "%macro" {
        state.in_macro = true;
        state.next_word = true;
        return Some("builtin");
    }
    if test(re!(plain r"title[1-9]"), &word) {
        return Some("def");
    }
    if word == "footnote" {
        stream.eat(|c| ('1'..='9').contains(&c));
        return Some("def");
    }
    if (state.in_data_step && mask & IN_DATA_STEP != 0)
        || (state.in_proc && mask & IN_PROC != 0)
        || (state.in_macro && mask & IN_MACRO != 0)
        || mask & ALL != 0
    {
        return Some(style);
    }
    None
}

impl Mode for Sas {
    type State = State;

    fn start(&self) -> State {
        State::default()
    }

    fn token(&self, stream: &mut Stream, state: &mut State) -> Option<&'static str> {
        if stream.eat_space() {
            return None;
        }
        tokenize(stream, state)
    }
}
