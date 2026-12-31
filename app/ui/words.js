// Everything the window says that depends on data.

const languageNames = new Intl.DisplayNames(["tr"], { type: "language" });
const LANGUAGES =
  "tr en af am ar as az ba be bg bn bo br bs ca cs cy da de el es et eu fa fi fo fr gl gu ha haw he hi hr ht hu hy id is it ja jw ka kk km kn ko la lb ln lo lt lv mg mi mk ml mn mr ms mt my ne nl nn no oc pa pl ps pt ro ru sa sd si sk sl sn so sq sr su sv sw ta te tg th tk tl tt uk ur uz vi yi yo yue zh".split(" ");

export function language(code) {
  // Whisper's own code for Javanese.
  const name = languageNames.of(code === "jw" ? "jv" : code);
  return name[0].toLocaleUpperCase("tr") + name.slice(1);
}

export function fillLanguages(select) {
  const [turkish, english, ...others] = LANGUAGES.map((code) => new Option(language(code), code));
  others.sort((a, b) => a.text.localeCompare(b.text, "tr"));
  select.append(new Option("Otomatik", ""), turkish, english, document.createElement("hr"), ...others);
}

export function clock(ms) {
  const seconds = Math.floor(ms / 1000);
  const [h, m, s] = [Math.floor(seconds / 3600), Math.floor(seconds / 60) % 60, seconds % 60];
  const two = (n) => String(n).padStart(2, "0");
  return h ? `${h}:${two(m)}:${two(s)}` : `${m}:${two(s)}`;
}

export function duration(ms) {
  const seconds = Math.max(1, Math.round(ms / 1000));
  const [h, m, s] = [Math.floor(seconds / 3600), Math.floor(seconds / 60) % 60, seconds % 60];
  if (h) return m ? `${h} sa ${m} dk` : `${h} sa`;
  if (m) return s && m < 10 ? `${m} dk ${s} sn` : `${m} dk`;
  return `${s} sn`;
}

export function day(ms) {
  const start = (date) => new Date(date.getFullYear(), date.getMonth(), date.getDate());
  const [now, then] = [new Date(), new Date(ms)];
  const days = Math.round((start(now) - start(then)) / 86_400_000);
  if (days <= 0) return "Bugün";
  if (days === 1) return "Dün";
  if (days < 7) return "Son 7 gün";
  const thisYear = now.getFullYear() === then.getFullYear();
  return then.toLocaleDateString("tr", { month: "long", year: thisYear ? undefined : "numeric" });
}

export function percent({ state, duration }) {
  return duration ? Math.min(99, Math.floor((state.position / duration) * 100)) : 0;
}

export const FAILURES = {
  missing: ["Dosya yerinde değil", "Taşınmış ya da silinmiş olabilir."],
  unsupported: ["Bu dosya açılamadı", "Dosya bozuk olabilir ya da türü desteklenmiyor."],
  silent: ["Bu videoda ses yok", ""],
  model: ["Yazıya dökülemedi", "Yeniden deneyin."],
  engine: ["Yazıya dökülemedi", "Yeniden deneyin. Yine olmazsa bilgisayarı yeniden başlatın."],
};

const megabytes = (bytes) => Math.round(bytes / 1_000_000);
export const MODEL_SIZE = 874_188_075;

/** Title, text and button of the download box. */
export function model(status, remaining) {
  const size = `${megabytes(MODEL_SIZE)} MB`;
  switch (status.name) {
    case "downloading": {
      const left = remaining === null ? "" : remaining < 90 ? ", az kaldı" : `, yaklaşık ${Math.round(remaining / 60)} dakika kaldı`;
      return { title: "İndiriliyor", text: `${megabytes(status.done)} / ${size}${left}`, button: "Durdur", part: status.done / MODEL_SIZE };
    }
    case "paused":
      return { title: "İndirme durduruldu", text: `${megabytes(status.done)} / ${size}. Kaldığı yerden sürer.`, button: "Sürdür" };
    case "interrupted":
      return { title: "İndirme yarıda kaldı", text: "İnternet bağlantınızı denetleyin. Kaldığı yerden sürer.", button: "Sürdür" };
    case "disk_full":
      return { title: "Diskte yer kalmadı", text: `İndirme için ${size} boş yer gerekiyor.`, button: "Yeniden dene" };
    default:
      return { title: "Başlamak için bir indirme gerekiyor", text: `Konuşmayı tanıyan dosya bir kez iner (${size}). Sonrasında internet gerekmez.`, button: "İndir" };
  }
}
