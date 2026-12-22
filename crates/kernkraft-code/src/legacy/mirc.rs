// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! mIRC scripts, ported from CodeMirror's `mirc.js`.

use super::{is_word, re, Mode, Stream};

pub(crate) struct Mirc;

#[derive(Default, Clone, Copy, PartialEq)]
enum Tokenize {
    #[default]
    Base,
    Comment,
    Unparsed,
}

#[derive(Default, Clone)]
pub(crate) struct State {
    tokenize: Tokenize,
    before_params: bool,
    in_params: bool,
}

const SPECIALS: &str = " $! $$ $& $? $+ $abook $abs $active $activecid $activewid $address $addtok $agent $agentname $agentstat $agentver $alias $and $anick $ansi2mirc $aop $appactive $appstate $asc $asctime $asin $atan $avoice $away $awaymsg $awaytime $banmask $base $bfind $binoff $biton $bnick $bvar $bytes $calc $cb $cd $ceil $chan $chanmodes $chantypes $chat $chr $cid $clevel $click $cmdbox $cmdline $cnick $color $com $comcall $comchan $comerr $compact $compress $comval $cos $count $cr $crc $creq $crlf $ctime $ctimer $ctrlenter $date $day $daylight $dbuh $dbuw $dccignore $dccport $dde $ddename $debug $decode $decompress $deltok $devent $dialog $did $didreg $didtok $didwm $disk $dlevel $dll $dllcall $dname $dns $duration $ebeeps $editbox $emailaddr $encode $error $eval $event $exist $feof $ferr $fgetc $file $filename $filtered $finddir $finddirn $findfile $findfilen $findtok $fline $floor $fopen $fread $fserve $fulladdress $fulldate $fullname $fullscreen $get $getdir $getdot $gettok $gmt $group $halted $hash $height $hfind $hget $highlight $hnick $hotline $hotlinepos $ial $ialchan $ibl $idle $iel $ifmatch $ignore $iif $iil $inelipse $ini $inmidi $inpaste $inpoly $input $inrect $inroundrect $insong $instok $int $inwave $ip $isalias $isbit $isdde $isdir $isfile $isid $islower $istok $isupper $keychar $keyrpt $keyval $knick $lactive $lactivecid $lactivewid $left $len $level $lf $line $lines $link $lock $lock $locked $log $logstamp $logstampfmt $longfn $longip $lower $ltimer $maddress $mask $matchkey $matchtok $md5 $me $menu $menubar $menucontext $menutype $mid $middir $mircdir $mircexe $mircini $mklogfn $mnick $mode $modefirst $modelast $modespl $mouse $msfile $network $newnick $nick $nofile $nopath $noqt $not $notags $notify $null $numeric $numok $oline $onpoly $opnick $or $ord $os $passivedcc $pic $play $pnick $port $portable $portfree $pos $prefix $prop $protect $puttok $qt $query $rand $r $rawmsg $read $readomo $readn $regex $regml $regsub $regsubex $remove $remtok $replace $replacex $reptok $result $rgb $right $round $scid $scon $script $scriptdir $scriptline $sdir $send $server $serverip $sfile $sha1 $shortfn $show $signal $sin $site $sline $snick $snicks $snotify $sock $sockbr $sockerr $sockname $sorttok $sound $sqrt $ssl $sreq $sslready $status $strip $str $stripped $syle $submenu $switchbar $tan $target $ticks $time $timer $timestamp $timestampfmt $timezone $tip $titlebar $toolbar $treebar $trust $ulevel $ulist $upper $uptime $url $usermode $v1 $v2 $var $vcmd $vcmdstat $vcmdver $version $vnick $vol $wid $width $wildsite $wildtok $window $wrap $xor ";
const KEYWORDS: &str = " abook ajinvite alias aline ame amsg anick aop auser autojoin avoice away background ban bcopy beep bread break breplace bset btrunc bunset bwrite channel clear clearall cline clipboard close cnick color comclose comopen comreg continue copy creq ctcpreply ctcps dcc dccserver dde ddeserver debug dec describe dialog did didtok disable disconnect dlevel dline dll dns dqwindow drawcopy drawdot drawfill drawline drawpic drawrect drawreplace drawrot drawsave drawscroll drawtext ebeeps echo editbox emailaddr enable events exit fclose filter findtext finger firewall flash flist flood flush flushini font fopen fseek fsend fserve fullname fwrite ghide gload gmove gopts goto gplay gpoint gqreq groups gshow gsize gstop gtalk gunload hadd halt haltdef hdec hdel help hfree hinc hload hmake hop hsave ial ialclear ialmark identd if ignore iline inc invite iuser join kick linesep links list load loadbuf localinfo log mdi me menubar mkdir mnick mode msg nick noop notice notify omsg onotice part partall pdcc perform play playctrl pop protect pvoice qme qmsg query queryn quit raw reload remini remote remove rename renwin reseterror resetidle return rlevel rline rmdir run ruser save savebuf saveini say scid scon server set showmirc signam sline sockaccept sockclose socklist socklisten sockmark sockopen sockpause sockread sockrename sockudp sockwrite sound speak splay sreq strip switchbar timer timestamp titlebar tnick tokenize toolbar topic tray treebar ulist unload unset unsetall updatenl url uwho var vcadd vcmd vcrem vol while whois window winhelp write writeint if isalnum isalpha isaop isavoice isban ischan ishop isignore isin isincs isletter islower isnotify isnum ison isop isprotect isreg isupper isvoice iswm iswmcs elseif else goto menu nicklist status title icon size option text edit button check radio box scroll list combo link tab item ";
const FUNCTIONS: &str = " if elseif else and not or eq ne in ni for foreach while switch ";

fn listed(list: &str, word: &str) -> bool {
    !word.is_empty() && list.contains(&format!(" {word} "))
}

fn is_operator(c: char) -> bool {
    "+-*&%=<>!?^/|".contains(c)
}

fn comment(stream: &mut Stream, state: &mut State) -> Option<&'static str> {
    let mut maybe_end = false;
    while let Some(ch) = stream.next() {
        if ch == '/' && maybe_end {
            state.tokenize = Tokenize::Base;
            break;
        }
        maybe_end = ch == '*';
    }
    Some("comment")
}

fn unparsed(stream: &mut Stream, state: &mut State) -> Option<&'static str> {
    let mut maybe_end = 0;
    while let Some(ch) = stream.next() {
        if ch == ';' && maybe_end == 2 {
            state.tokenize = Tokenize::Base;
            break;
        }
        if ch == ')' {
            maybe_end += 1;
        } else if ch != ' ' {
            maybe_end = 0;
        }
    }
    Some("meta")
}

fn base(stream: &mut Stream, state: &mut State) -> Option<&'static str> {
    let before_params = state.before_params;
    state.before_params = false;
    let ch = stream.next()?;
    if "[]{}(),.".contains(ch) {
        if ch == '(' && before_params {
            state.in_params = true;
        } else if ch == ')' {
            state.in_params = false;
        }
        return None;
    }
    if ch.is_ascii_digit() {
        stream.eat_while(|c| is_word(c) || c == '.');
        return Some("number");
    }
    if ch == '\\' {
        stream.eat_char('\\');
        stream.next();
        return Some("number");
    }
    if ch == '/' && stream.eat_char('*') {
        state.tokenize = Tokenize::Comment;
        return comment(stream, state);
    }
    if ch == ';' && stream.match_re(re!(stream r" *\( *\(")).is_some() {
        state.tokenize = Tokenize::Unparsed;
        return unparsed(stream, state);
    }
    if ch == ';' && !state.in_params {
        stream.skip_to_end();
        return Some("comment");
    }
    if ch == '"' {
        stream.eat_char('"');
        return Some("keyword");
    }
    if ch == '$' {
        stream.eat_while(|c| c.is_ascii_alphanumeric() || "$_.:".contains(c));
        if listed(SPECIALS, &stream.current().to_lowercase()) {
            return Some("keyword");
        }
        state.before_params = true;
        return Some("builtin");
    }
    if ch == '%' {
        stream.eat_while(|c| !",()".contains(c) && !c.is_whitespace());
        state.before_params = true;
        return Some("string");
    }
    if is_operator(ch) {
        stream.eat_while(is_operator);
        return Some("operator");
    }
    stream.eat_while(|c| is_word(c) || "$_{}".contains(c));
    let word = stream.current().to_lowercase();
    if listed(KEYWORDS, &word) {
        return Some("keyword");
    }
    if listed(FUNCTIONS, &word) {
        state.before_params = true;
        return Some("keyword");
    }
    None
}

impl Mode for Mirc {
    type State = State;

    fn start(&self) -> State {
        State::default()
    }

    fn token(&self, stream: &mut Stream, state: &mut State) -> Option<&'static str> {
        if stream.eat_space() {
            return None;
        }
        match state.tokenize {
            Tokenize::Base => base(stream, state),
            Tokenize::Comment => comment(stream, state),
            Tokenize::Unparsed => unparsed(stream, state),
        }
    }
}
