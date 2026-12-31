import * as find from "./find.js";
import * as player from "./player.js";
import * as words from "./words.js";

const { invoke } = window.__TAURI__.core;
const { listen } = window.__TAURI__.event;
const $ = (id) => document.getElementById(id);

const recordings = new Map();
let model = { name: "ready" };
let settings;
let selected = null;
/** The paragraphs on screen and the recording they belong to. */
let shown = { id: null, paragraphs: [] };

const el = (name, properties = {}, ...children) => {
  const element = Object.assign(document.createElement(name), properties);
  element.append(...children);
  return element;
};

// --- List

function status(recording) {
  const { state } = recording;
  if (state.name === "waiting") return "Sırada";
  if (state.name === "working") return `Yazıya dökülüyor, %${words.percent(recording)}`;
  if (state.name === "failed") return words.FAILURES[state.reason][0];
  return recording.duration ? words.duration(recording.duration) : "";
}

const sorted = () => [...recordings.values()].sort((a, b) => b.added - a.added || a.id - b.id);

function drawList() {
  const focused = document.activeElement?.dataset.id;
  const rows = [];
  let day;
  for (const recording of sorted()) {
    if (words.day(recording.added) !== day) {
      day = words.day(recording.added);
      rows.push(el("h2", { textContent: day }));
    }
    const row = el("button", { type: "button", title: recording.title }, el("b", { textContent: recording.title }), el("span"));
    row.dataset.id = recording.id;
    row.onclick = () => select(recording.id);
    rows.push(row);
  }
  $("list").replaceChildren(...rows);
  for (const id of recordings.keys()) drawRow(id);
  if (focused) $("list").querySelector(`[data-id="${focused}"]`)?.focus();
}

function drawRow(id) {
  const row = $("list").querySelector(`[data-id="${id}"]`);
  const recording = recordings.get(id);
  row.classList.toggle("failed", recording.state.name === "failed");
  row.setAttribute("aria-current", id === selected);
  row.querySelector("b").textContent = recording.title;
  row.querySelector("span").textContent = status(recording);
}

$("list").onkeydown = (event) => {
  const by = { ArrowDown: 1, ArrowUp: -1 }[event.key];
  if (!by) return;
  event.preventDefault();
  const rows = [...$("list").querySelectorAll("button")];
  const next = rows[rows.indexOf(document.activeElement) + by];
  next?.focus();
  next?.click();
};

function select(id) {
  const before = selected;
  selected = id;
  if (before !== id) {
    endRename();
    find.close();
    $("page").scrollTop = 0;
  }
  for (const other of [before, id]) if (recordings.has(other)) drawRow(other);
  draw();
}

// --- Text

function paragraph(sentences) {
  const text = el("p");
  for (const sentence of sentences) {
    const span = el("span", { textContent: sentence.text });
    span.dataset.start = sentence.start;
    span.dataset.end = sentence.end;
    text.append(span, " ");
  }
  return el("div", {}, el("time", { textContent: words.clock(sentences[0].start) }), text);
}

/** Changes only what is new, so that a selection or the place in a long text stays. */
function drawText(id, paragraphs) {
  const next = paragraphs.map((p) => JSON.stringify(p));
  let same = 0;
  if (shown.id === id) while (same < next.length && next[same] === shown.paragraphs[same]) same++;
  while ($("text").childElementCount > same) $("text").lastElementChild.remove();
  $("text").append(...paragraphs.slice(same).map(paragraph));
  shown = { id, paragraphs: next };
  find.refresh();
}

async function loadText(id) {
  const paragraphs = await invoke("read", { id });
  if (id !== selected) return;
  drawText(id, paragraphs);
  drawPane();
}

$("text").onclick = (event) => {
  const start = event.target.dataset.start;
  if (start && getSelection().isCollapsed) player.playFrom(Number(start));
};

let scrolled = 0;
$("page").addEventListener("wheel", () => (scrolled = Date.now()), { passive: true });

function follow(ms) {
  const last = $("text").querySelector(".playing");
  const sentences = $("text").querySelectorAll("span");
  let [low, high] = [0, sentences.length];
  while (low < high) {
    const middle = (low + high) >> 1;
    if (sentences[middle].dataset.start <= ms) low = middle + 1;
    else high = middle;
  }
  const now = ms > 0 || player.playing() ? sentences[low - 1] : undefined;
  if (now === last) return;
  last?.classList.remove("playing");
  now?.classList.add("playing");
  // Whoever is reading elsewhere is left alone.
  if (now && player.playing() && Date.now() - scrolled > 4000) now.scrollIntoView({ block: "nearest", behavior: "smooth" });
}

// --- Pane

function message(title, text = "", button = "", action = null) {
  const box = $("message");
  box.hidden = !title;
  box.querySelector("h2").textContent = title;
  box.querySelector("p").textContent = text;
  box.querySelector("button").textContent = button;
  box.querySelector("button").hidden = !button;
  box.querySelector("button").onclick = action;
}

const again = (id, language) => invoke("again", { id, language });

function drawPane() {
  const recording = recordings.get(selected);
  if (!recording) return;
  const { state } = recording;
  const working = state.name === "working";
  const hasText = shown.id === selected && shown.paragraphs.length > 0;

  $("title").textContent = recording.title;
  $("title").title = recording.path;
  $("meta").textContent = [
    working && status(recording),
    recording.duration && words.duration(recording.duration),
    recording.language && words.language(recording.language),
  ].filter(Boolean).join(" · ");
  $("actions").hidden = !hasText || state.name !== "done";
  $("progress").toggleAttribute("data-on", working);
  $("progress").value = working ? words.percent(recording) / 100 : 0;

  if (state.name === "waiting") {
    message("Sırada", model.name === "ready" ? "Birazdan başlayacak." : "İndirme bitince başlayacak.");
  } else if (working) {
    message(hasText ? "" : "Dinleniyor…");
  } else if (state.name === "failed") {
    message(...words.FAILURES[state.reason], "Yeniden dene", () => again(recording.id, recording.chosen_language));
  } else {
    message(hasText ? "" : "Bu kayıtta konuşma duyulmadı");
  }
  player.open(hasText ? recording : null);
}

function draw() {
  document.body.toggleAttribute("data-empty", recordings.size === 0);
  document.body.dataset.view = recordings.has(selected) ? "recording" : "welcome";
  if (!recordings.has(selected)) {
    player.open(null);
    return;
  }
  if (shown.id !== selected) drawText(selected, []);
  drawPane();
  const { state } = recordings.get(selected);
  if (["working", "done"].includes(state.name)) loadText(selected);
}

function update(recording) {
  const before = recordings.get(recording.id);
  if (!before) return;
  recordings.set(recording.id, recording);
  drawRow(recording.id);
  if (recording.id === selected) draw();
}

// --- Actions

function confirmOn(button, text) {
  const before = button.dataset.text ?? button.textContent;
  button.dataset.text = before;
  // Keeps its width, so nothing beside it moves.
  button.style.minWidth = `${button.offsetWidth}px`;
  button.firstChild.data = text;
  clearTimeout(button.timer);
  button.timer = setTimeout(() => (button.firstChild.data = before), 1600);
}

function notice(text) {
  $("notice").textContent = text;
  $("notice").showPopover();
  clearTimeout(notice.timer);
  notice.timer = setTimeout(() => $("notice").hidePopover(), 5000);
}

function endRename(keep = true) {
  const input = $("rename");
  if (input.hidden) return;
  const recording = recordings.get(Number(input.dataset.id));
  const title = input.value.trim();
  input.hidden = true;
  $("title").hidden = false;
  if (keep && recording && title && title !== recording.title) invoke("rename", { id: recording.id, title });
}

function ask(dialog) {
  dialog.returnValue = "";
  dialog.showModal();
  return new Promise((done) => dialog.addEventListener("close", () => done(dialog.returnValue === "yes"), { once: true }));
}

const actions = {
  rename() {
    const input = $("rename");
    input.dataset.id = selected;
    input.value = recordings.get(selected).title;
    input.hidden = false;
    $("title").hidden = true;
    input.focus();
    input.select();
  },
  async again() {
    const { id, chosen_language, language } = recordings.get(selected);
    $("again-language").value = chosen_language ?? language ?? "";
    if (await ask($("again"))) again(id, $("again-language").value || null);
  },
  reveal: () => invoke("reveal", { id: selected }),
  async remove() {
    const id = selected;
    if (!(await ask($("remove")))) return;
    const order = sorted().map((r) => r.id);
    const at = order.indexOf(id);
    recordings.delete(id);
    invoke("remove", { id });
    drawList();
    select(order[at + 1] ?? order[at - 1] ?? null);
  },
};

const chooseFiles = () => invoke("choose_files");
$("add").onclick = $("choose").onclick = chooseFiles;
$("open-find").onclick = find.open;
$("copy").onclick = async () => {
  await navigator.clipboard.writeText(await invoke("plain_text", { id: selected }));
  confirmOn($("copy"), "Kopyalandı");
};
for (const item of $("save-menu").children) item.onclick = () => invoke("save", { id: selected, format: item.dataset.format });
for (const item of $("more-menu").children) item.onclick = () => actions[item.dataset.do]();
$("rename").onblur = () => endRename();
$("rename").onkeydown = (event) => {
  if (event.key === "Enter") endRename();
  if (event.key === "Escape") endRename(false);
};

for (const menu of document.querySelectorAll(".menu")) {
  menu.addEventListener("click", () => menu.hidePopover(), { capture: true });
  menu.addEventListener("toggle", (event) => event.newState === "open" && menu.firstElementChild.focus());
  menu.addEventListener("keydown", (event) => {
    const items = [...menu.children];
    const at = items.indexOf(document.activeElement);
    const next = { ArrowDown: at + 1, ArrowUp: at - 1, Home: 0, End: -1 }[event.key];
    if (next === undefined) return;
    event.preventDefault();
    items.at(next % items.length).focus();
  });
}

document.addEventListener("keydown", (event) => {
  const typing = event.target.closest?.("input[type=text], textarea, select, button, dialog, .menu");
  if (event.ctrlKey && event.key === "o") {
    event.preventDefault();
    chooseFiles();
  } else if (event.ctrlKey && event.key === "f") {
    event.preventDefault();
    if (!$("actions").hidden && document.body.dataset.view === "recording") find.open();
  } else if (event.key === " " && !typing && !$("player").hidden) {
    event.preventDefault();
    player.toggle();
  } else if (event.key === "F5" || (event.ctrlKey && ["r", "p", "g"].includes(event.key))) {
    event.preventDefault();
  }
});
document.addEventListener("contextmenu", (event) => {
  if (!event.target.closest("input[type=text], textarea, #text")) event.preventDefault();
});

// --- Download

let started = null;

function drawModel() {
  const box = $("model");
  document.body.dataset.model = model.name === "ready" ? "ready" : "needed";
  box.hidden = model.name === "ready";
  if (box.hidden) return;
  let remaining = null;
  if (model.name === "downloading") {
    if (model.done && !started) started = { at: Date.now(), done: model.done };
    const seconds = started ? (Date.now() - started.at) / 1000 : 0;
    const speed = seconds > 3 ? (model.done - started.done) / seconds : 0;
    if (speed) remaining = (words.MODEL_SIZE - model.done) / speed;
  } else {
    started = null;
  }
  const { title, text, button, part } = words.model(model, remaining);
  box.querySelector("strong").textContent = title;
  box.querySelector("p").textContent = text;
  box.querySelector("progress").hidden = part === undefined;
  box.querySelector("progress").value = part ?? 0;
  box.querySelector("button").textContent = button;
  box.querySelector("button").className = part === undefined ? "primary" : "";
  box.querySelector("button").onclick = () => invoke(part === undefined ? "download_model" : "stop_download");
}

// --- Settings

function saveSettings() {
  settings = { language: $("language").value || null, names: $("names").value.trim(), save_beside: $("save-beside").checked };
  invoke("change_settings", { settings });
}

$("open-settings").onclick = () => {
  $("language").value = settings.language ?? "";
  $("names").value = settings.names;
  $("save-beside").checked = settings.save_beside;
  $("settings").showModal();
};
$("settings").onclose = saveSettings;

function drawUpdate(version) {
  $("update").hidden = !version;
  $("update").textContent = `Yeni sürüm: ${version}`;
}
$("update").onclick = () => invoke("open_update");

// --- Start

words.fillLanguages($("language"));
words.fillLanguages($("again-language"));
find.start();
player.start(follow);

await Promise.all([
  listen("recording", ({ payload }) => update(payload)),
  listen("added", ({ payload }) => {
    if (!payload.length) return notice("Burada ses ya da video dosyası yok");
    for (const recording of payload) recordings.set(recording.id, recording);
    drawList();
    select(payload[0].id);
  }),
  listen("model", ({ payload }) => {
    model = payload;
    drawModel();
    drawPane();
  }),
  listen("saved", ({ payload }) => (payload ? confirmOn($("save"), "Kaydedildi") : notice("Buraya kaydedilemedi. Başka bir klasör seçin."))),
  listen("dragging", ({ payload }) => ($("drop").hidden = !payload)),
  listen("update", ({ payload }) => drawUpdate(payload)),
]);

const start = await invoke("start");
model = start.model;
settings = start.settings;
for (const recording of start.recordings) recordings.set(recording.id, recording);
$("version").textContent = `Sürüm ${start.version}`;
drawUpdate(start.update);
drawModel();
drawList();
select(sorted()[0]?.id ?? null);
invoke("show");
