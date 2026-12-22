// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

// The Markdown preview page's script. The app puts a body rendered by
// kernkraft-markdown into the page with kernPreview.show, and this script
// finishes it: maths with KaTeX, code colouring with highlight.js, diagrams
// with Mermaid (each library loaded the first time a body needs it), and a
// labelled placeholder for an image that cannot load. Maths or a diagram that
// fails stays as its source with the error under it, and is reported to the
// app with its source lines. A click on a link is never followed by the page:
// it is sent to the app. The app also finds text, scrolls to a source line
// and hears which line is at the top, all through data-sourcepos. An app that
// shows the page in a frame makes the same calls by message (see the end).
(function (window, document) {
  "use strict";

  var listeners = [];
  var strings = { imageMissing: "" };
  var dark = false;
  var loaded = {};
  var matches = [];
  var current = -1;
  // The latest show: an earlier one still finishing stops and sends nothing.
  var generation = 0;
  // Diagrams are drawn one at a time across shows, since Mermaid is not
  // re-entrant.
  var drawing = Promise.resolve();

  function emit(event) {
    listeners.forEach(function (fn) {
      try {
        fn(event);
      } catch (e) {
        // A listener's failure is the app's, not the page's.
      }
    });
  }

  function content() {
    return document.getElementById("content") || document.body;
  }

  function all(root, selector) {
    return Array.prototype.slice.call(root.querySelectorAll(selector));
  }

  // The first and last source lines of the block `el` is in.
  function lines(el) {
    var block = el.closest ? el.closest("[data-sourcepos]") : null;
    var match = block && /^(\d+):\d+-(\d+):\d+$/.exec(block.getAttribute("data-sourcepos"));
    return match ? [Number(match[1]), Number(match[2])] : [0, 0];
  }

  // Loads a bundle script, once; resolves even if it fails, so one missing
  // library leaves the rest of the page working.
  function script(src, global) {
    if (window[global]) return Promise.resolve();
    if (!loaded[src]) {
      loaded[src] = new Promise(function (resolve) {
        var el = document.createElement("script");
        el.src = src;
        el.onload = el.onerror = function () { resolve(); };
        document.head.appendChild(el);
      });
    }
    return loaded[src];
  }

  function stylesheet(href, id) {
    var el = id ? document.getElementById(id) : null;
    if (!el) {
      if (!id && document.querySelector("link[href='" + href + "']")) return;
      el = document.createElement("link");
      el.rel = "stylesheet";
      if (id) el.id = id;
      document.head.appendChild(el);
    }
    if (el.getAttribute("href") !== href) el.setAttribute("href", href);
  }

  function errorNote(el, className, message) {
    var note = document.createElement("div");
    note.className = className;
    note.textContent = message;
    el.parentNode.insertBefore(note, el.nextSibling);
  }

  function typesetMaths(root, problems) {
    var katex = window.katex;
    if (!katex) return;
    all(root, "[data-math-style]").forEach(function (el) {
      var display = el.getAttribute("data-math-style") === "display";
      var tex = el.textContent;
      // A math code block becomes a block of display maths.
      var target = el;
      if (el.tagName === "CODE" && el.parentNode && el.parentNode.tagName === "PRE") {
        var pre = el.parentNode;
        target = document.createElement("div");
        target.className = "math-block";
        target.setAttribute("data-math-style", "display");
        if (pre.hasAttribute("data-sourcepos")) target.setAttribute("data-sourcepos", pre.getAttribute("data-sourcepos"));
        target.textContent = tex;
        pre.parentNode.replaceChild(target, pre);
      }
      try {
        katex.render(tex, target, { displayMode: display, throwOnError: true, output: "htmlAndMathml" });
      } catch (e) {
        var message = String((e && e.message) || e);
        target.textContent = tex;
        target.classList.add("math-error");
        target.setAttribute("title", message);
        problems.push({ lines: lines(target), kind: "math", message: message });
      }
    });
  }

  function colourCode(root) {
    var hljs = window.hljs;
    if (!hljs) return;
    hljs.configure({ ignoreUnescapedHTML: true });
    all(root, "pre > code[class*='language-']").forEach(function (el) {
      var match = /language-([\w#+.-]+)/.exec(el.className);
      if (match && match[1] !== "mermaid" && match[1] !== "math" && hljs.getLanguage(match[1])) hljs.highlightElement(el);
    });
  }

  // Draws the diagrams of `root` after any drawing an earlier show left,
  // stopping at the first block once `stale()` says a newer show began.
  function drawDiagrams(root, problems, stale) {
    var mine = drawing.then(function () {
      return drawEach(root, problems, stale);
    });
    drawing = mine.then(null, function () {});
    return mine;
  }

  function drawEach(root, problems, stale) {
    var mermaid = window.mermaid;
    if (!mermaid || stale()) return Promise.resolve();
    try {
      mermaid.initialize({ startOnLoad: false, securityLevel: "strict", theme: dark ? "dark" : "default" });
    } catch (e) {
      // initialize only stores options.
    }
    var blocks = all(root, "pre > code.language-mermaid");
    return blocks.reduce(function (done, code, index) {
      return done.then(function () {
        if (stale()) return;
        var pre = code.parentNode;
        var source = code.textContent;
        return Promise.resolve()
          .then(function () { return mermaid.render("kern-diagram-" + index, source); })
          .then(function (result) {
            if (stale() || !pre.parentNode) return;
            var diagram = document.createElement("div");
            diagram.className = "mermaid-diagram";
            if (pre.hasAttribute("data-sourcepos")) diagram.setAttribute("data-sourcepos", pre.getAttribute("data-sourcepos"));
            diagram.innerHTML = result && result.svg ? result.svg : "";
            pre.parentNode.replaceChild(diagram, pre);
          })
          .catch(function (e) {
            if (stale() || !pre.parentNode) return;
            // The diagram stays as its source text, with the error under it.
            var message = String((e && e.message) || e);
            errorNote(pre, "diagram-error", message);
            problems.push({ lines: lines(pre), kind: "diagram", message: message });
          });
      });
    }, Promise.resolve());
  }


  function markMissing(img) {
    if (!img.parentNode || img.getAttribute("data-missing")) return;
    img.setAttribute("data-missing", "1");
    var label = document.createElement("span");
    label.className = "image-missing";
    var alt = img.getAttribute("alt");
    label.textContent = strings.imageMissing + (alt ? ": " + alt : "");
    img.parentNode.replaceChild(label, img);
  }

  function watchImages(root) {
    all(root, "img").forEach(function (img) {
      // kernkraft-markdown writes `data:,` for an image it did not inline.
      if (img.getAttribute("src") === "data:," || (img.complete && img.naturalWidth === 0 && img.getAttribute("src"))) {
        markMissing(img);
      } else {
        img.addEventListener("error", function () { markMissing(img); });
      }
    });
  }

  // Puts `html` into `root`. It is parsed in an inert template first, so
  // nothing in it acts before `meta` and `base` are taken out: a `meta`
  // refresh would move the page away, and a `base` would change where its
  // links point.
  function fill(root, html) {
    var template = document.createElement("template");
    template.innerHTML = html;
    all(template.content, "meta, base").forEach(function (el) {
      el.parentNode.removeChild(el);
    });
    root.textContent = "";
    root.appendChild(template.content);
  }

  function show(page) {
    placed = null;
    var mine = ++generation;
    var stale = function () {
      return mine !== generation;
    };
    var root = content();
    findClear();
    fill(root, page.body || "");
    watchImages(root);
    var waits = [];
    if (page.hasMath) {
      stylesheet("katex/katex.min.css");
      waits.push(script("katex/katex.min.js", "katex"));
    }
    if (page.hasCode) {
      stylesheet(dark ? "highlight/github-dark.min.css" : "highlight/github.min.css", "highlight-theme");
      waits.push(script("highlight/highlight.min.js", "hljs"));
    }
    if (page.hasMermaid) waits.push(script("mermaid/mermaid.min.js", "mermaid"));
    var problems = [];
    return Promise.all(waits)
      .then(function () {
        if (stale()) return;
        if (page.hasMath) typesetMaths(root, problems);
        if (page.hasCode) colourCode(root);
        if (page.hasMermaid) return drawDiagrams(root, problems, stale);
      })
      .then(function () {
        if (stale()) return;
        var event = { type: "problems", problems: problems };
        if (page.token !== undefined) event.token = page.token;
        emit(event);
      });
  }

  function setStrings(next) {
    if (next && typeof next.imageMissing === "string") strings.imageMissing = next.imageMissing;
  }

  function setTheme(theme) {
    theme = theme || {};
    dark = !!theme.dark;
    var root = document.documentElement;
    root.setAttribute("data-theme", dark ? "dark" : "light");
    var names = { background: "--bg", text: "--text", muted: "--muted", accent: "--accent", surface: "--surface", border: "--border" };
    Object.keys(names).forEach(function (key) {
      if (typeof theme[key] === "string") root.style.setProperty(names[key], theme[key]);
    });
    // Font families for text and code, as an app's own CSS gives them; the page's bundled faces
    // stay the default and the fallback. A value that is not a plain list of names is ignored.
    var fonts = { textFont: "--text-font", codeFont: "--code-font" };
    Object.keys(fonts).forEach(function (key) {
      var value = theme[key];
      if (typeof value === "string" && /^[\p{L}\p{N} ,'"._-]{1,300}$/u.test(value)) {
        root.style.setProperty(fonts[key], value + ", " + (key === "textFont" ? '"Outfit", sans-serif' : '"IBM Plex Mono", monospace'));
      }
    });
    // The body's text size in CSS pixels; headings and code scale with it.
    if (typeof theme.fontSize === "number" && isFinite(theme.fontSize) && theme.fontSize > 0) {
      root.style.setProperty("--text-size", theme.fontSize + "px");
    }
    if (document.getElementById("highlight-theme")) {
      stylesheet(dark ? "highlight/github-dark.min.css" : "highlight/github.min.css", "highlight-theme");
    }
  }

  // Find: every match in the text of the body, each wrapped in a mark.
  function escapeRegExp(text) {
    return text.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
  }

  function find(query, options) {
    findClear();
    options = options || {};
    if (!query) return { total: 0 };
    var source = escapeRegExp(query);
    if (options.wholeWord) source = "(?<![\\p{L}\\p{N}_])" + source + "(?![\\p{L}\\p{N}_])";
    var pattern = new RegExp(source, options.matchCase ? "gu" : "giu");
    var root = content();
    var texts = [];
    var walker = document.createTreeWalker(root, 4 /* NodeFilter.SHOW_TEXT */);
    for (var node = walker.nextNode(); node; node = walker.nextNode()) texts.push(node);
    texts.forEach(function (text) {
      var value = text.nodeValue;
      var found = [];
      pattern.lastIndex = 0;
      for (var m = pattern.exec(value); m; m = pattern.exec(value)) {
        if (m[0].length === 0) {
          pattern.lastIndex++;
          continue;
        }
        found.push([m.index, m.index + m[0].length]);
      }
      if (!found.length) return;
      var parent = text.parentNode;
      var at = 0;
      found.forEach(function (range) {
        if (range[0] > at) parent.insertBefore(document.createTextNode(value.slice(at, range[0])), text);
        var mark = document.createElement("mark");
        mark.className = "find-match";
        mark.textContent = value.slice(range[0], range[1]);
        parent.insertBefore(mark, text);
        matches.push(mark);
        at = range[1];
      });
      if (at < value.length) parent.insertBefore(document.createTextNode(value.slice(at)), text);
      parent.removeChild(text);
    });
    return { total: matches.length };
  }

  function findStep(direction) {
    if (!matches.length) return { current: 0, total: 0 };
    if (current >= 0) matches[current].classList.remove("find-current");
    current = current < 0 ? (direction < 0 ? matches.length - 1 : 0) : (current + (direction < 0 ? -1 : 1) + matches.length) % matches.length;
    var mark = matches[current];
    mark.classList.add("find-current");
    if (mark.scrollIntoView) mark.scrollIntoView({ block: "center" });
    return { current: current + 1, total: matches.length };
  }

  function findClear() {
    // Joining the texts of an element walks all its children, so each parent is joined once,
    // after its last match.
    var parents = new Set();
    matches.forEach(function (mark) {
      var parent = mark.parentNode;
      if (!parent) return;
      parent.replaceChild(document.createTextNode(mark.textContent), mark);
      parents.add(parent);
    });
    parents.forEach(function (parent) {
      parent.normalize();
    });
    matches = [];
    current = -1;
  }

  // Line sync, through the blocks' data-sourcepos.
  function blocks() {
    return all(content(), "[data-sourcepos]").map(function (el) {
      var range = lines(el);
      return { el: el, line: range[0], end: Math.max(range[0], range[1]) };
    });
  }

  // A source line may be fractional: 12.25 is a quarter of the way through line 12. The block
  // that holds a line is scrolled to in proportion to the lines it spans, so a page that follows
  // a scroll moves as smoothly as the text it follows, not a block at a time.
  function scrollToLine(line) {
    var best = null;
    blocks().forEach(function (block) {
      if (block.line <= line && (!best || block.line >= best.line)) best = block;
    });
    if (!best) {
      if (window.scrollTo) window.scrollTo(0, 0);
      return;
    }
    var part = Math.min(Math.max((line - best.line) / (best.end + 1 - best.line), 0), 1);
    var rect = best.el.getBoundingClientRect ? best.el.getBoundingClientRect() : null;
    if (part > 0 && rect && window.scrollTo) {
      window.scrollTo(0, (window.scrollY || 0) + rect.top + part * rect.height);
    } else if (best.el.scrollIntoView) {
      best.el.scrollIntoView({ block: "start" });
    }
  }

  // Where each block sits in the page, measured once and kept until the body or the page's size
  // changes (a new body, a picture or diagram that loads, a narrower window), so a scroll costs
  // no measuring of every block on each frame.
  var placed = null;
  function placements() {
    if (placed) return placed;
    var y = window.scrollY || 0;
    placed = blocks().map(function (block) {
      var rect = block.el.getBoundingClientRect ? block.el.getBoundingClientRect() : null;
      return { line: block.line, end: block.end, top: rect ? rect.top + y : 0, height: rect ? rect.height : 0 };
    });
    return placed;
  }
  if (typeof window.ResizeObserver === "function") {
    new window.ResizeObserver(function () { placed = null; }).observe(document.documentElement);
  }
  window.addEventListener("resize", function () { placed = null; });

  // The source line at the top of the page, with how far into its block the top is.
  function topLine() {
    var list = placements();
    var y = window.scrollY || 0;
    for (var i = 0; i < list.length; i++) {
      var top = list[i].top - y;
      if (top + list[i].height > 0) {
        var into = top < 0 && list[i].height > 0 ? Math.min(-top / list[i].height, 1) : 0;
        return list[i].line + into * (list[i].end + 1 - list[i].line);
      }
    }
    return list.length ? list[list.length - 1].line : 1;
  }

  var scrollPending = false;
  window.addEventListener("scroll", function () {
    if (scrollPending) return;
    scrollPending = true;
    var later = window.requestAnimationFrame || function (fn) { return window.setTimeout(fn, 16); };
    later(function () {
      scrollPending = false;
      emit({ type: "scroll", line: topLine() });
    });
  });

  // A link is never followed by the page; the app decides. A link to a place
  // in the page also scrolls there.
  document.addEventListener("click", function (event) {
    var link = event.target && event.target.closest ? event.target.closest("a") : null;
    if (!link) return;
    event.preventDefault();
    var href = link.getAttribute("href") || "";
    emit({ type: "link", href: href });
    if (href.charAt(0) === "#") {
      var id = href.slice(1);
      try {
        id = decodeURIComponent(id);
      } catch (e) {
        // Keep the id as written.
      }
      var target = id ? document.getElementById(id) || document.getElementsByName(id)[0] : null;
      if (target && target.scrollIntoView) target.scrollIntoView({ block: "start" });
    }
  });

  var api = {
    show: show,
    setStrings: setStrings,
    setTheme: setTheme,
    find: find,
    findStep: findStep,
    findClear: findClear,
    scrollToLine: scrollToLine,
    topLine: topLine
  };

  window.kernPreview = {
    show: show,
    setStrings: setStrings,
    setTheme: setTheme,
    find: find,
    findStep: findStep,
    findClear: findClear,
    scrollToLine: scrollToLine,
    topLine: topLine,
    onEvent: function (fn) { if (typeof fn === "function") listeners.push(fn); }
  };

  // In a frame, the same calls arrive as messages from the parent window, for
  // an app that shows the page in a sandboxed iframe it cannot reach directly
  // (Kern Desktop). A call is { kernPreview: 1, id, method, args }; its answer
  // goes back as { kernPreview: 1, id, result } or { kernPreview: 1, id, error },
  // and every event as { kernPreview: 1, event }. Only the parent window is
  // listened to; the document's own HTML runs no script, so it cannot send one.
  // The answers name no origin: a sandboxed page cannot know its parent's, and
  // a message to the parent window reaches that window alone.
  var PROTOCOL = 1;
  var parentWindow = window.parent;

  function tell(message) {
    message.kernPreview = PROTOCOL;
    try {
      parentWindow.postMessage(message, "*");
    } catch (e) {
      // A parent that is gone hears nothing.
    }
  }

  // A key pressed in the page reaches the page alone: the parent window hears
  // nothing of it. The keys that can be the app's own (any with Ctrl, Alt or
  // Meta, and F1 to F12) are passed on as a "key" event, for the app to take as
  // if pressed there. Copy, cut, paste and select all (Ctrl or Meta with C, X,
  // V, A or Insert, and no Shift or Alt) act on the page's text, so they stay
  // with it and are not passed on. The page keeps every key's own effect: it
  // has none of the app's shortcuts to clash with.
  var PAGE_KEYS = ["a", "c", "v", "x", "insert"];

  function passedOn(event) {
    if (/^F([1-9]|1[0-2])$/.test(event.key)) return true;
    if (!event.ctrlKey && !event.altKey && !event.metaKey) return false;
    var key = String(event.key).toLowerCase();
    var pageOwn = (event.ctrlKey || event.metaKey) && !event.altKey && !event.shiftKey;
    return !(pageOwn && PAGE_KEYS.indexOf(key) !== -1);
  }

  if (parentWindow && parentWindow !== window && typeof parentWindow.postMessage === "function") {
    listeners.push(function (event) { tell({ event: event }); });
    document.addEventListener("keydown", function (event) {
      if (!passedOn(event)) return;
      tell({
        event: {
          type: "key",
          key: event.key,
          code: event.code,
          ctrlKey: !!event.ctrlKey,
          altKey: !!event.altKey,
          shiftKey: !!event.shiftKey,
          metaKey: !!event.metaKey
        }
      });
    });
    window.addEventListener("message", function (message) {
      if (message.source !== parentWindow) return;
      var call = message.data;
      if (!call || typeof call !== "object" || call.kernPreview !== PROTOCOL) return;
      var id = call.id;
      var fn = Object.prototype.hasOwnProperty.call(api, call.method) ? api[call.method] : null;
      if (!fn) {
        tell({ id: id, error: "no method " + String(call.method) });
        return;
      }
      var args = Array.isArray(call.args) ? call.args : [];
      Promise.resolve()
        .then(function () { return fn.apply(null, args); })
        .then(
          function (result) { tell({ id: id, result: result === undefined ? null : result }); },
          function (error) { tell({ id: id, error: String((error && error.message) || error) }); }
        );
    });
  }
})(window, document);
