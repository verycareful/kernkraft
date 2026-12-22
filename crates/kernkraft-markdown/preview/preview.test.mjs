// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

// Tests of the preview page's script, run with `node --test preview.test.mjs`
// on linkedom's DOM. KaTeX, highlight.js and Mermaid are stood in for by
// small fakes set on the window before the script runs, so a test decides
// what each library accepts.

import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { parseHTML } from "linkedom";

const read = (name) => readFileSync(new URL(name, import.meta.url), "utf8");

// The page with its script run, the libraries in `globals` already loaded.
function page(globals = {}) {
  const { window, document } = parseHTML(read("preview.html"));
  // A page that is not in a frame is its own parent, as in a browser. linkedom's windows share
  // one object underneath, so every page here says which parent it has.
  topLevel(window);
  Object.assign(window, globals);
  new Function("window", "document", read("preview.js"))(window, document);
  const events = [];
  window.kernPreview.onEvent((event) => events.push(event));
  return { window, document, preview: window.kernPreview, events };
}

function topLevel(window) {
  Object.defineProperty(window, "parent", { value: window, configurable: true });
}

const problemsOf = (events) => events.filter((e) => e.type === "problems").flatMap((e) => e.problems);

test("mermaid_error_is_reported", async () => {
  const mermaid = {
    initialize() {},
    async render(id, source) {
      if (source.includes("bad")) throw new Error("Parse error on line 1");
      return { svg: "<svg id='" + id + "'></svg>" };
    },
  };
  const { document, preview, events } = page({ mermaid });
  await preview.show({
    body:
      '<pre data-sourcepos="1:1-3:3"><code class="language-mermaid">graph TD\nA--&gt;B\n</code></pre>\n' +
      '<pre data-sourcepos="5:1-7:3"><code class="language-mermaid">graph bad\n</code></pre>\n',
    hasMermaid: true,
  });
  assert.equal(document.querySelectorAll(".mermaid-diagram svg").length, 1);
  const kept = document.querySelector("pre code.language-mermaid");
  assert.equal(kept.textContent, "graph bad\n");
  const note = kept.parentNode.nextElementSibling;
  assert.equal(note.className, "diagram-error");
  assert.equal(note.textContent, "Parse error on line 1");
  assert.deepEqual(problemsOf(events), [{ lines: [5, 7], kind: "diagram", message: "Parse error on line 1" }]);
});

test("math_error_is_reported", async () => {
  const katex = {
    render(tex, el) {
      if (tex.includes("\\bad")) throw new Error("KaTeX parse error: Undefined control sequence: \\bad");
      el.innerHTML = '<span class="katex">' + tex + "</span>";
    },
  };
  const { document, preview, events } = page({ katex });
  await preview.show({
    body:
      '<p data-sourcepos="1:1-1:14">x <span data-math-style="inline">\\bad</span></p>\n' +
      '<pre data-sourcepos="3:1-5:3"><code class="language-math" data-math-style="display">x^2\n</code></pre>\n',
    hasMath: true,
  });
  const bad = document.querySelector("span.math-error");
  assert.equal(bad.textContent, "\\bad");
  const block = document.querySelector("div.math-block");
  assert.equal(block.getAttribute("data-sourcepos"), "3:1-5:3");
  assert.ok(block.querySelector(".katex"));
  assert.equal(document.querySelector("pre"), null);
  const problems = problemsOf(events);
  assert.equal(problems.length, 1);
  assert.deepEqual(problems[0].lines, [1, 1]);
  assert.equal(problems[0].kind, "math");
  assert.match(problems[0].message, /Undefined control sequence/);
});

test("problems_event_comes_once_per_show", async () => {
  const { preview, events } = page();
  await preview.show({ body: "<p>plain</p>" });
  assert.deepEqual(events, [{ type: "problems", problems: [] }]);
});

test("link_click_is_sent_not_followed", async () => {
  const { window, document, preview, events } = page();
  await preview.show({ body: '<p><a href="https://example.com/x"><em>out</em></a> <a href="#here">in</a></p><h2 id="here">H</h2>' });
  for (const target of [document.querySelector("em"), document.querySelector("a[href='#here']")]) {
    const click = new window.Event("click", { bubbles: true, cancelable: true });
    target.dispatchEvent(click);
    assert.equal(click.defaultPrevented, true);
  }
  assert.deepEqual(
    events.filter((e) => e.type === "link"),
    [
      { type: "link", href: "https://example.com/x" },
      { type: "link", href: "#here" },
    ],
  );
});

test("missing_image_is_labelled", async () => {
  const { window, document, preview } = page();
  preview.setStrings({ imageMissing: "Image not available" });
  await preview.show({
    body: '<p><img src="data:," alt="Diagram"> <img src="data:image/png;base64,AAAA" alt="Broken"> <img src="data:," alt=""></p>',
  });
  const broken = document.querySelector("img");
  broken.dispatchEvent(new window.Event("error"));
  const labels = [...document.querySelectorAll("span.image-missing")].map((s) => s.textContent);
  assert.deepEqual(labels, ["Image not available: Diagram", "Image not available: Broken", "Image not available"]);
  assert.equal(document.querySelector("img"), null);
});

test("stylesheet_goes_by_first_letter", () => {
  const css = read("preview.css");
  assert.ok(css.includes("unicode-bidi: plaintext"));
  for (const side of ["padding-left", "border-left", "margin-left"]) assert.ok(!css.includes(side), side);
});

test("find_counts", async () => {
  const { document, preview } = page();
  await preview.show({ body: "<p>a b a a</p><p>banana A</p>" });
  assert.deepEqual(preview.find("a", { wholeWord: true }), { total: 4 });
  assert.deepEqual(preview.find("a", { wholeWord: true, matchCase: true }), { total: 3 });
  assert.equal(document.querySelectorAll("mark.find-match").length, 3);
  assert.deepEqual(preview.findStep(1), { current: 1, total: 3 });
  assert.deepEqual(preview.findStep(-1), { current: 3, total: 3 });
  assert.equal(document.querySelectorAll("mark.find-current").length, 1);
  assert.deepEqual(preview.find("an"), { total: 2 });
  preview.findClear();
  assert.equal(document.querySelectorAll("mark").length, 0);
  assert.equal(document.getElementById("content").textContent, "a b a abanana A");
  assert.deepEqual(preview.findStep(1), { current: 0, total: 0 });
});

test("clearing_a_find_joins_a_paragraph_once_however_many_matches", async () => {
  const { document, preview } = page();
  const text = "e ".repeat(2000);
  await preview.show({ body: "<p>" + text + "</p>" });
  const paragraph = document.querySelector("p");
  assert.deepEqual(preview.find("e"), { total: 2000 });
  let calls = 0;
  const normalize = paragraph.normalize;
  paragraph.normalize = function () {
    calls++;
    return normalize.call(this);
  };
  preview.findClear();
  assert.equal(calls, 1);
  assert.equal(paragraph.childNodes.length, 1);
  assert.equal(paragraph.textContent, text);
});

test("libraries_load_only_when_needed", async () => {
  const { document, preview } = page();
  await preview.show({ body: "<p>x</p>" });
  assert.equal(document.querySelectorAll("head script").length, 1);
  assert.equal(document.querySelectorAll("head link").length, 1);
});

test("theme_sets_colours_and_code_style", async () => {
  const hljs = { configure() {}, getLanguage: (name) => name === "rust", highlightElement(el) { el.classList.add("hljs"); } };
  const { document, preview } = page({ hljs });
  preview.setTheme({ dark: true, background: "#000", text: "#fff" });
  await preview.show({ body: '<pre><code class="language-rust">fn x() {}</code></pre><pre><code class="language-nope">y</code></pre>', hasCode: true });
  assert.equal(document.documentElement.getAttribute("data-theme"), "dark");
  assert.equal(document.getElementById("highlight-theme").getAttribute("href"), "highlight/github-dark.min.css");
  assert.ok(document.querySelector("code.language-rust").classList.contains("hljs"));
  assert.ok(!document.querySelector("code.language-nope").classList.contains("hljs"));
  preview.setTheme({ dark: false });
  assert.equal(document.getElementById("highlight-theme").getAttribute("href"), "highlight/github.min.css");
});

test("theme_sets_the_text_size_and_ignores_a_bad_one", () => {
  const { document, preview } = page({});
  preview.setTheme({ dark: false, fontSize: 20 });
  assert.equal(document.documentElement.style.getPropertyValue("--text-size"), "20px");
  preview.setTheme({ dark: false, fontSize: -1 });
  preview.setTheme({ dark: false, fontSize: "30px" });
  assert.equal(document.documentElement.style.getPropertyValue("--text-size"), "20px");
});

test("theme_sets_text_and_code_fonts_and_ignores_unsafe_ones", () => {
  const { document, preview } = page({});
  const style = document.documentElement.style;
  preview.setTheme({ dark: false, textFont: '"Noto Sans", system-ui', codeFont: "Fira Code" });
  assert.equal(style.getPropertyValue("--text-font"), '"Noto Sans", system-ui, "Outfit", sans-serif');
  assert.equal(style.getPropertyValue("--code-font"), 'Fira Code, "IBM Plex Mono", monospace');
  preview.setTheme({ dark: false, textFont: "x; background: url(y)", codeFont: "a}b" });
  assert.equal(style.getPropertyValue("--text-font"), '"Noto Sans", system-ui, "Outfit", sans-serif');
  assert.equal(style.getPropertyValue("--code-font"), 'Fira Code, "IBM Plex Mono", monospace');
});

test("a_fractional_line_scrolls_that_far_into_its_block_and_the_top_says_how_far", async () => {
  const { window, document, preview } = page({});
  await preview.show({ body: '<p data-sourcepos="1:1-4:10">a</p><p data-sourcepos="6:1-6:5">b</p>' });
  const first = document.querySelector("p");
  let rect = { top: 100, bottom: 500, height: 400 };
  first.getBoundingClientRect = () => rect;
  const to = [];
  window.scrollY = 0;
  window.scrollTo = (x, y) => to.push(y);
  preview.scrollToLine(3);
  assert.deepEqual(to, [300]);
  rect = { top: -100, bottom: 300, height: 400 };
  assert.equal(preview.topLine(), 2);
  // Measured once: a scroll moves the top through the kept positions.
  rect = { top: 9999, bottom: 9999, height: 1 };
  window.scrollY = 200;
  assert.equal(preview.topLine(), 4);
  // A new body is measured again.
  await preview.show({ body: '<p data-sourcepos="1:1-1:3">c</p>' });
  document.querySelector("p").getBoundingClientRect = () => ({ top: 0, bottom: 20, height: 20 });
  window.scrollY = 0;
  assert.equal(preview.topLine(), 1);
});

test("page_has_no_inline_script_or_style", () => {
  const html = read("preview.html");
  const { document } = parseHTML(html);
  assert.ok([...document.querySelectorAll("script")].every((s) => s.getAttribute("src")));
  assert.equal(document.querySelectorAll("style, [style]").length, 0);
  assert.ok(document.querySelector("link[href='preview.css']"));
  assert.ok(document.getElementById("content"));
});

// The page in a frame: a parent window that keeps what the page posts to it, and a way to send a
// message to the page as if from `source`.
function framed() {
  const posted = [];
  const parent = { postMessage: (data, target) => posted.push({ data, target }) };
  const { window, document } = parseHTML(read("preview.html"));
  Object.defineProperty(window, "parent", { value: parent, configurable: true });
  new Function("window", "document", read("preview.js"))(window, document);
  const send = (data, source = parent) => {
    const message = new window.Event("message");
    Object.defineProperty(message, "data", { value: data });
    Object.defineProperty(message, "source", { value: source });
    window.dispatchEvent(message);
  };
  const settle = () => new Promise((resolve) => setTimeout(resolve, 0));
  return { window, document, parent, posted, send, settle };
}

test("a_frame_takes_calls_from_its_parent_and_answers_them", async () => {
  const { document, posted, send, settle } = framed();
  send({ kernPreview: 1, id: 1, method: "show", args: [{ body: '<p data-sourcepos="1:1-1:9">a b a a</p>' }] });
  await settle();
  assert.equal(document.querySelector("p").textContent, "a b a a");
  send({ kernPreview: 1, id: 2, method: "find", args: ["a", { wholeWord: true }] });
  await settle();
  const answers = posted.filter((m) => "id" in m.data).map((m) => m.data);
  assert.deepEqual(answers, [
    { id: 1, result: null, kernPreview: 1 },
    { id: 2, result: { total: 3 }, kernPreview: 1 },
  ]);
  assert.ok(posted.every((m) => m.target === "*"));
});

test("a_frame_sends_its_events_to_the_parent", async () => {
  const { document, posted, send, settle } = framed();
  send({ kernPreview: 1, id: 1, method: "show", args: [{ body: '<p><a href="https://example.org/">x</a></p>' }] });
  await settle();
  document.querySelector("a").click();
  const events = posted.filter((m) => "event" in m.data).map((m) => m.data.event);
  assert.deepEqual(events.find((e) => e.type === "link"), { type: "link", href: "https://example.org/" });
  assert.ok(events.some((e) => e.type === "problems"));
});

test("a_frame_ignores_messages_not_from_its_parent_or_not_calls", async () => {
  const { document, posted, send, settle } = framed();
  const show = { kernPreview: 1, id: 1, method: "show", args: [{ body: "<p>x</p>" }] };
  send(show, { postMessage() {} });
  send({ id: 2, method: "show", args: [{ body: "<p>y</p>" }] });
  send("show");
  send(null);
  await settle();
  assert.equal(document.querySelector("p"), null);
  assert.deepEqual(posted, []);
});

test("a_frame_refuses_a_method_the_page_does_not_offer", async () => {
  const { posted, send, settle } = framed();
  for (const method of ["onEvent", "constructor", "__proto__", "toString"]) {
    send({ kernPreview: 1, id: method, method, args: [] });
  }
  await settle();
  const errors = posted.map((m) => m.data);
  assert.equal(errors.length, 4);
  assert.ok(errors.every((m) => typeof m.error === "string" && !("result" in m)), JSON.stringify(errors));
});

// A keydown in the page, as a browser fires it.
function press(window, document, key, mods = {}) {
  const event = new window.Event("keydown", { bubbles: true });
  for (const [k, v] of Object.entries({ key, code: mods.code ?? "", ctrlKey: false, altKey: false, shiftKey: false, metaKey: false, ...mods })) {
    Object.defineProperty(event, k, { value: v });
  }
  document.body.dispatchEvent(event);
}

test("a_frame_passes_the_apps_keys_on_and_keeps_its_own", () => {
  const { window, document, posted } = framed();
  press(window, document, "f", { ctrlKey: true, code: "KeyF" });
  press(window, document, "1", { ctrlKey: true, altKey: true, code: "Digit1" });
  press(window, document, "F8", { shiftKey: true, code: "F8" });
  press(window, document, "ArrowLeft", { altKey: true });
  // With Shift, C is no longer copy, so it is the app's.
  press(window, document, "C", { ctrlKey: true, shiftKey: true });
  // Copy, cut, paste and select all stay with the page, and plain typing is not the app's.
  press(window, document, "c", { ctrlKey: true });
  press(window, document, "a", { ctrlKey: true });
  press(window, document, "v", { metaKey: true });
  press(window, document, "Insert", { ctrlKey: true });
  press(window, document, "x");
  press(window, document, "PageDown");
  press(window, document, "F13");
  const keys = posted.map((m) => m.data.event).filter((e) => e && e.type === "key");
  assert.deepEqual(
    keys.map((k) => [k.key, k.ctrlKey, k.altKey, k.shiftKey, k.metaKey]),
    [
      ["f", true, false, false, false],
      ["1", true, true, false, false],
      ["F8", false, false, true, false],
      ["ArrowLeft", false, true, false, false],
      ["C", true, false, true, false],
    ]
  );
  assert.equal(keys[1].code, "Digit1");
  assert.ok(posted.every((m) => m.target === "*" && m.data.kernPreview === 1));
});

test("a_page_that_is_not_in_a_frame_passes_no_key_on", () => {
  const { window, document, events } = page();
  press(window, document, "f", { ctrlKey: true });
  assert.deepEqual(events, []);
});

test("a_page_that_is_not_in_a_frame_listens_to_no_message", async () => {
  const { window, document } = parseHTML(read("preview.html"));
  topLevel(window);
  new Function("window", "document", read("preview.js"))(window, document);
  const message = new window.Event("message");
  Object.defineProperty(message, "data", { value: { kernPreview: 1, id: 1, method: "show", args: [{ body: "<p>x</p>" }] } });
  Object.defineProperty(message, "source", { value: window });
  window.dispatchEvent(message);
  await new Promise((resolve) => setTimeout(resolve, 0));
  assert.equal(document.querySelector("p"), null);
});

test("meta_and_base_in_the_body_are_dropped", async () => {
  const { document, preview } = page();
  await preview.show({
    body:
      '<p data-sourcepos="1:1-1:4">kept</p>\n' +
      '<meta http-equiv="refresh" content="0;url=https://example.org/">\n' +
      '<div data-sourcepos="3:1-3:30"><base href="https://example.org/"><a href="#x">x</a></div>\n',
  });
  const root = document.getElementById("content");
  assert.equal(root.querySelectorAll("meta, base").length, 0);
  assert.equal(root.querySelector("p").textContent, "kept");
  assert.equal(root.querySelector("a").getAttribute("href"), "#x");
});

// A mermaid fake whose renders wait until the test lets each go, and that
// counts how many run at once.
function heldMermaid() {
  const held = [];
  const state = { running: 0, most: 0 };
  const mermaid = {
    initialize() {},
    render(id, source) {
      state.running += 1;
      state.most = Math.max(state.most, state.running);
      return new Promise((resolve, reject) => {
        held.push(() => {
          state.running -= 1;
          if (source.includes("bad")) reject(new Error("Parse error in " + source.trim()));
          else resolve({ svg: "<svg id='" + id + "'></svg>" });
        });
      });
    },
  };
  return { mermaid, held, state };
}

const settle = () => new Promise((resolve) => setTimeout(resolve, 0));

const diagram = (line, source) =>
  `<pre data-sourcepos="${line}:1-${line + 2}:3"><code class="language-mermaid">${source}\n</code></pre>\n`;

test("an_overtaken_show_sends_no_problems", async () => {
  const { mermaid, held } = heldMermaid();
  const { document, preview, events } = page({ mermaid });
  const first = preview.show({ body: diagram(1, "graph bad A"), hasMermaid: true, token: 1 });
  await settle();
  const second = preview.show({ body: '<p data-sourcepos="1:1-1:5">later</p>\n', token: 2 });
  await second;
  held.splice(0).forEach((go) => go());
  await first;
  const sent = events.filter((e) => e.type === "problems");
  assert.deepEqual(sent, [{ type: "problems", problems: [], token: 2 }]);
  assert.equal(document.getElementById("content").textContent.trim(), "later");
  assert.equal(document.querySelectorAll(".diagram-error").length, 0);
});

test("diagrams_are_drawn_one_at_a_time_across_shows", async () => {
  const { mermaid, held, state } = heldMermaid();
  const { preview, events } = page({ mermaid });
  const first = preview.show({ body: diagram(1, "graph A") + diagram(5, "graph B"), hasMermaid: true });
  await settle();
  const second = preview.show({ body: diagram(1, "graph bad C"), hasMermaid: true, token: "b" });
  for (let i = 0; i < 10 && (held.length || state.running); i += 1) {
    held.splice(0).forEach((go) => go());
    await settle();
  }
  await Promise.all([first, second]);
  assert.equal(state.most, 1);
  const sent = events.filter((e) => e.type === "problems");
  assert.equal(sent.length, 1);
  assert.equal(sent[0].token, "b");
  assert.deepEqual(sent[0].problems, [{ lines: [1, 3], kind: "diagram", message: "Parse error in graph bad C" }]);
});

test("a_show_without_a_token_sends_none", async () => {
  const { preview, events } = page();
  await preview.show({ body: "<p>x</p>" });
  assert.deepEqual(events.filter((e) => e.type === "problems"), [{ type: "problems", problems: [] }]);
});
