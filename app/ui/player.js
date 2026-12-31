import { clock } from "./words.js";

const SPEEDS = [0.75, 1, 1.25, 1.5, 2];
const $ = (id) => document.getElementById(id);
const audio = new Audio();
audio.preload = "metadata";

let source = null;
let converted = false;
let known = 0;
let onTime = () => {};

const length = () => (Number.isFinite(audio.duration) ? audio.duration * 1000 : known);

function draw() {
  const now = audio.currentTime * 1000;
  $("time").textContent = clock(now);
  $("length").textContent = clock(Math.round(length() / 1000) * 1000);
  if (!$("seek").matches(":active")) $("seek").value = length() ? now / length() : 0;
  $("seek").style.setProperty("--part", length() ? now / length() : 0);
  $("seek").setAttribute("aria-valuetext", clock(now));
  $("play").querySelector("use").setAttribute("href", audio.paused ? "#i-play" : "#i-pause");
  $("play").setAttribute("aria-label", audio.paused ? "Oynat" : "Duraklat");
}

/** Opens a recording, or closes the player with `null`. */
export function open(recording) {
  const id = recording?.id ?? null;
  known = recording?.duration ?? 0;
  if (id !== source) {
    source = id;
    converted = false;
    audio.pause();
    if (id === null) audio.removeAttribute("src");
    else audio.src = `http://recording.localhost/${id}`;
  }
  $("player").hidden = id === null;
  draw();
}

export function playFrom(ms) {
  audio.currentTime = ms / 1000;
  audio.play().catch(() => {});
}

export function toggle() {
  if (audio.paused) audio.play().catch(() => {});
  else audio.pause();
}

export const playing = () => !audio.paused;

export function start(listener) {
  onTime = listener;
  $("play").onclick = toggle;
  $("seek").oninput = () => (audio.currentTime = ($("seek").value * length()) / 1000);
  for (const speed of SPEEDS) {
    const item = document.createElement("button");
    item.type = "button";
    item.role = "menuitemradio";
    item.textContent = `${speed.toLocaleString("tr")}×`;
    item.ariaChecked = String(speed === 1);
    item.onclick = () => {
      audio.playbackRate = audio.defaultPlaybackRate = speed;
      $("speed").textContent = item.textContent;
      for (const other of $("speed-menu").children) other.ariaChecked = String(other === item);
    };
    $("speed-menu").append(item);
  }
  for (const event of ["play", "pause", "ended", "loadedmetadata", "seeked", "timeupdate"]) {
    audio.addEventListener(event, () => {
      draw();
      onTime(audio.currentTime * 1000);
    });
  }
  audio.addEventListener("error", () => {
    if (source === null) return;
    if (converted) {
      $("player").hidden = true;
      return;
    }
    // The browser does not know this format; ask for a plain copy.
    converted = true;
    audio.src = `http://recording.localhost/${source}/wav`;
  });
}
