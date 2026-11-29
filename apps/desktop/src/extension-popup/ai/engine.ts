





export type Outline = {
  url: string;
  title: string;

  width: number;
  height: number;
  text: string;
  assets: { url: string; name: string }[];
  svgs: { name: string; svg: string }[];
  fonts: { family: string; weight: string; style: string; file: string }[];
};

export type SitePage = { url: string; title: string; snapshot: string; shot: string; outline: string };
export type Manifest = { start: string; title: string; pages: SitePage[] };

export type Model = { id: string; name: string };

export type ProjectFile = { path: string; text: string };


export type Round = { n: number; files: ProjectFile[]; shot: string; diff: number; regions: [number, number][]; tokens: number };



type ModelRow = { id: string; display_name?: string; modalities?: { input?: string[] } };


export async function listModels(gateway: string, signal?: AbortSignal): Promise<Model[]> {
  const r = await fetch(`${gateway}/v1/models`, { signal });
  if (!r.ok) throw new Error(`HTTP ${r.status}`);
  const rows: ModelRow[] = (await r.json()).data ?? [];
  return rows.filter((m) => !m.modalities?.input || m.modalities.input.includes("image")).map((m) => ({ id: m.id, name: m.display_name || m.id }));
}

type Content = { type: "text"; text: string } | { type: "image_url"; image_url: { url: string } };
export type Message = { role: "system" | "user" | "assistant"; content: string | Content[] };


export async function callModel(
  gateway: string,
  model: string,
  messages: Message[],
  onText: (text: string) => void,
  signal: AbortSignal,
): Promise<{ text: string; tokens: number }> {
  const r = await fetch(`${gateway}/v1/chat/completions`, {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify({ model, messages, stream: true, stream_options: { include_usage: true }, max_tokens: 32000, temperature: 0.2 }),
    signal,
  });
  if (!r.ok || !r.body) {
    const body = await r.text().catch(() => "");
    let msg = body.slice(0, 300);
    try {
      msg = JSON.parse(body).error?.message || msg;
    } catch {

    }
    throw Object.assign(new Error(msg || `HTTP ${r.status}`), { status: r.status });
  }
  const reader = r.body.getReader();
  const dec = new TextDecoder();
  let buf = "",
    text = "",
    tokens = 0;
  for (;;) {
    const { value, done } = await reader.read();
    if (done) break;
    buf += dec.decode(value, { stream: true });
    let i;
    while ((i = buf.indexOf("\n")) >= 0) {
      const line = buf.slice(0, i).trim();
      buf = buf.slice(i + 1);
      if (!line.startsWith("data:")) continue;
      const data = line.slice(5).trim();
      if (data === "[DONE]") continue;
      try {
        const j = JSON.parse(data);
        const d = j.choices?.[0]?.delta?.content;
        if (typeof d === "string" && d) {
          text += d;
          onText(text);
        }
        if (j.usage) tokens = (j.usage.prompt_tokens || 0) + (j.usage.completion_tokens || 0);
        if (j.error) throw new Error(j.error.message || String(j.error));
      } catch (e) {
        if (e instanceof SyntaxError) continue;
        throw e;
      }
    }
  }
  return { text, tokens };
}



const FILE_OPEN = "<<<FILE ";
const FILE_CLOSE = "<<<END FILE>>>";

const SYSTEM = `You rebuild an existing web page as a clean, editable static project that a person will keep working on.

You get:
- screenshots of the original page, top to bottom;
- an outline of its visible elements, one per line, indented by nesting: tag, [x,y,width,height] in CSS pixels, the computed styles that differ from the parent (c color, bg background-color, ff font-family, fs font-size, fw font-weight, lh line-height, ls letter-spacing, ta text-align, r border-radius, sh box-shadow, d display, fd flex-direction, jc justify-content, ai align-items, gap, p padding, bgimg background image), the element's own text in “…”, and image/link references;
- the fonts the page uses and the local asset files you may reference.

Write:
- index.html and styles.css; add script.js only when an interaction really needs it (menus, tabs, carousels). No frameworks, no build step, no external URLs or CDNs.
- Reference images, SVGs and fonts only by the asset paths given (for example assets/i3.png). Load fonts with @font-face from the given files and keep the original family names, with sensible fallbacks.
- Semantic HTML, readable class names, CSS custom properties for the main colors and spacing. Lay it out with flexbox/grid, not absolute positioning, so it stays editable and responsive.
- Match the original at the given viewport width: every section top to bottom, the same text, positions, sizes, spacing, colors, font sizes, weights and line heights. Where the original shows video or canvas, use the given poster image or a block of the right size and color.
- Keep links' href values as in the outline.

Output only files, in exactly this format, with nothing before, between or after them:
${FILE_OPEN}index.html>>>
...file content...
${FILE_CLOSE}
${FILE_OPEN}styles.css>>>
...file content...
${FILE_CLOSE}`;

const MAX_OUTLINE = 180_000;

function inputsText(o: Outline, sliceH: number): string {
  const fonts = o.fonts.filter((f) => f.file).map((f) => `- "${f.family}" weight ${f.weight} style ${f.style}: ${f.file}`);
  const assets = [...o.assets.filter((a) => !a.name.startsWith("assets/f")).map((a) => `- ${a.name} (from ${a.url.slice(0, 160)})`), ...o.svgs.map((s) => `- ${s.name} (an inline SVG from the page)`)];
  const outline = o.text.length > MAX_OUTLINE ? o.text.slice(0, MAX_OUTLINE) + "\n… (outline cut)" : o.text;
  return [
    `Page: ${o.title} (${o.url})`,
    `Viewport width: ${o.width} CSS px. Page height: ${o.height} CSS px. Each screenshot covers about ${sliceH} CSS px of the page.`,
    "",
    "Fonts:",
    fonts.length ? fonts.join("\n") : "- (none recorded: use system fonts that look closest)",
    "",
    "Assets you may reference:",
    assets.length ? assets.join("\n") : "- (none)",
    "",
    "Outline:",
    outline,
  ].join("\n");
}

const img = (url: string): Content => ({ type: "image_url", image_url: { url } });


export function firstMessages(o: Outline, original: string[], sliceH: number): Message[] {
  return [
    { role: "system", content: SYSTEM },
    {
      role: "user",
      content: [{ type: "text", text: inputsText(o, sliceH) + "\n\nScreenshots of the original page follow, top to bottom." }, ...original.map(img)],
    },
  ];
}


export function nextMessages(prev: Message[], round: Round, rendered: string[], o: Outline): Message[] {
  const where = round.regions
    .slice(0, 8)
    .map(([a, b]) => `y ${Math.round(a)}–${Math.round(b)} px`)
    .join(", ");
  return [
    ...prev,
    { role: "assistant", content: round.files.map((f) => `${FILE_OPEN}${f.path}>>>\n${f.text}\n${FILE_CLOSE}`).join("\n") },
    {
      role: "user",
      content: [
        {
          type: "text",
          text:
            `Your version rendered at ${o.width} px wide differs from the original on ${(round.diff * 100).toFixed(1)}% of the page` +
            (where ? `, most around ${where}` : "") +
            ". The screenshots below show your version, top to bottom, with the differing areas boxed in red. Compare them with the original screenshots above " +
            "and fix the differences: missing or extra sections, wrong sizes, spacing, colors, fonts, images. Output all files again in full, in the same format.",
        },
        ...rendered.map(img),
      ],
    },
  ];
}


export function parseFiles(text: string): ProjectFile[] {
  const out: ProjectFile[] = [];
  let at = 0;
  for (;;) {
    const i = text.indexOf(FILE_OPEN, at);
    if (i < 0) break;
    const j = text.indexOf(">>>", i + FILE_OPEN.length);
    if (j < 0) break;
    const path = text.slice(i + FILE_OPEN.length, j).trim();
    const k = text.indexOf(FILE_CLOSE, j + 3);
    const body = text.slice(j + 3, k < 0 ? text.length : k).replace(/^\r?\n/, "").replace(/\r?\n$/, "");
    if (/^[\w-]+\.(html|css|js)$/.test(path) || /^assets\/[\w./-]+$/.test(path)) out.push({ path, text: body });
    if (k < 0) break;
    at = k + FILE_CLOSE.length;
  }
  return out;
}


export function usedAssets(files: ProjectFile[], o: Outline): { url: string; to: string }[] {
  const all = files.map((f) => f.text).join("\n");
  return o.assets.filter((a) => all.includes(a.name)).map((a) => ({ url: a.url, to: a.name }));
}


export function usedSvgs(files: ProjectFile[], o: Outline): ProjectFile[] {
  const all = files.map((f) => f.text).join("\n");
  return o.svgs.filter((s) => all.includes(s.name)).map((s) => ({ path: s.name, text: s.svg }));
}



const load = (src: string) =>
  new Promise<HTMLImageElement>((ok, no) => {
    const i = new Image();
    i.onload = () => ok(i);
    i.onerror = () => no(new Error("image"));
    i.src = src;
  });


export async function slices(src: string, cssWidth: number, max = 6, sliceCss = 1600): Promise<{ urls: string[]; sliceH: number }> {
  const im = await load(src);
  const k = im.naturalWidth / cssWidth;
  const cssH = im.naturalHeight / k;
  const n = Math.min(max, Math.max(1, Math.ceil(cssH / sliceCss)));
  const per = cssH / n;
  const outW = Math.min(1280, cssWidth);
  const scale = outW / cssWidth;
  const urls: string[] = [];
  for (let i = 0; i < n; i++) {
    const c = document.createElement("canvas");
    c.width = outW;
    c.height = Math.round(per * scale);
    c.getContext("2d")!.drawImage(im, 0, i * per * k, im.naturalWidth, per * k, 0, 0, c.width, c.height);
    urls.push(c.toDataURL("image/jpeg", 0.82));
  }
  return { urls, sliceH: Math.round(per) };
}

const GRID_W = 320;
const CELL = 8;



export async function compare(original: string, rendered: string, cssWidth: number): Promise<{ diff: number; regions: [number, number][]; marked: string }> {
  const [a, b] = await Promise.all([load(original), load(rendered)]);
  const ha = Math.round((a.naturalHeight * GRID_W) / a.naturalWidth);
  const hb = Math.round((b.naturalHeight * GRID_W) / b.naturalWidth);
  const H = Math.max(ha, hb);
  const px = (im: HTMLImageElement, h: number) => {
    const c = document.createElement("canvas");
    c.width = GRID_W;
    c.height = H;
    const g = c.getContext("2d", { willReadFrequently: true })!;
    g.fillStyle = "#808080";
    g.fillRect(0, 0, GRID_W, H);
    g.drawImage(im, 0, 0, GRID_W, h);
    return g.getImageData(0, 0, GRID_W, H).data;
  };
  const da = px(a, ha),
    db = px(b, hb);
  const cols = GRID_W / CELL,
    rows = Math.ceil(H / CELL);
  let bad = 0;
  const rowBad = new Array(rows).fill(0);
  for (let r = 0; r < rows; r++)
    for (let c = 0; c < cols; c++) {
      let sum = 0,
        n = 0;
      for (let y = r * CELL; y < Math.min(H, r * CELL + CELL); y++)
        for (let x = c * CELL; x < c * CELL + CELL; x++) {
          const i = (y * GRID_W + x) * 4;
          sum += Math.abs(da[i] - db[i]) + Math.abs(da[i + 1] - db[i + 1]) + Math.abs(da[i + 2] - db[i + 2]);
          n++;
        }
      const outside = r * CELL >= Math.min(ha, hb);
      if (outside || sum / n / 3 > 28) {
        bad++;
        rowBad[r]++;
      }
    }

  const toCss = cssWidth / GRID_W;
  const regions: [number, number][] = [];
  let start = -1;
  for (let r = 0; r <= rows; r++) {
    const on = r < rows && rowBad[r] > cols / 4;
    if (on && start < 0) start = r;
    if (!on && start >= 0) {
      regions.push([start * CELL * toCss, r * CELL * toCss]);
      start = -1;
    }
  }
  regions.sort((x, y) => y[1] - y[0] - (x[1] - x[0]));

  const c = document.createElement("canvas");
  c.width = b.naturalWidth;
  c.height = b.naturalHeight;
  const g = c.getContext("2d")!;
  g.drawImage(b, 0, 0);
  const k = b.naturalWidth / cssWidth;
  g.strokeStyle = "rgba(230, 30, 30, 0.9)";
  g.lineWidth = Math.max(2, 3 * k);
  for (const [y0, y1] of regions) g.strokeRect(g.lineWidth, y0 * k, c.width - 2 * g.lineWidth, Math.min(c.height, y1 * k) - y0 * k);
  return { diff: bad / (cols * rows), regions, marked: c.toDataURL("image/jpeg", 0.85) };
}
