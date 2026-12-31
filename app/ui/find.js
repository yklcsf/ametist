// Search inside the open text. Marks matches without touching the text itself.

const $ = (id) => document.getElementById(id);
let matches = [];
let current = 0;

const fold = (text) => text.toLocaleLowerCase("tr");

function show(scroll) {
  CSS.highlights.clear();
  const wanted = $("find-text").value.trim();
  $("find-count").textContent = !wanted ? "" : matches.length ? `${current + 1} / ${matches.length}` : "Yok";
  if (!matches.length) return;
  CSS.highlights.set("match", new Highlight(...matches));
  const now = new Highlight(matches[current]);
  now.priority = 1;
  CSS.highlights.set("match-now", now);
  if (scroll) matches[current].startContainer.parentElement.scrollIntoView({ block: "center" });
}

/** Looks again, for example after more text has arrived. */
export function refresh(scroll = false) {
  if ($("find").hidden) return;
  const wanted = fold($("find-text").value.trim());
  matches = [];
  if (wanted) {
    const walker = document.createTreeWalker($("text"), NodeFilter.SHOW_TEXT, (node) =>
      node.parentElement.localName === "time" ? NodeFilter.FILTER_REJECT : NodeFilter.FILTER_ACCEPT,
    );
    while (walker.nextNode()) {
      const text = fold(walker.currentNode.data);
      for (let at = text.indexOf(wanted); at >= 0; at = text.indexOf(wanted, at + wanted.length)) {
        if (at + wanted.length > walker.currentNode.length) break;
        const range = new Range();
        range.setStart(walker.currentNode, at);
        range.setEnd(walker.currentNode, at + wanted.length);
        matches.push(range);
      }
    }
  }
  current = Math.min(current, Math.max(0, matches.length - 1));
  show(scroll);
}

function step(by) {
  if (!matches.length) return;
  current = (current + by + matches.length) % matches.length;
  show(true);
}

export function open() {
  const selected = getSelection().toString().trim();
  if (selected && selected.length < 60) $("find-text").value = selected;
  $("find").hidden = false;
  $("find-text").focus();
  $("find-text").select();
  current = 0;
  refresh(true);
}

export function close() {
  if ($("find").hidden) return;
  $("find").hidden = true;
  matches = [];
  CSS.highlights.clear();
  $("page").focus();
}

export function start() {
  $("find-text").oninput = () => {
    current = 0;
    refresh(true);
  };
  $("find").onsubmit = (event) => {
    event.preventDefault();
    step(1);
  };
  $("find-previous").onclick = () => step(-1);
  $("find-close").onclick = close;
  $("find").onkeydown = (event) => {
    if (event.key === "Escape") close();
    if (event.key === "Enter" && event.shiftKey) {
      event.preventDefault();
      step(-1);
    }
  };
}
