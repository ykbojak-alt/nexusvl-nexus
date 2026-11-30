export const GITHUB_REPO = "ykbojak-alt/nexusvl-nexus";
export const GITHUB = `https://github.com/${GITHUB_REPO}`;
export const RELEASES = `${GITHUB}/releases/latest`;

const written = {
  meta: {
    title: "NexusVL · Save videos from the web to your devices",
    description: "Paste a link or click beside a video in your browser. Choose quality, search transcripts, trim clips and organize everything in your Library.",
  },
  nav: { features: "Features", extension: "Browser extension", ai: "AI assistant", opensource: "Free and open source", download: "Download for free" },
  hero: {
    eyebrow: "A video library for your computer and phone",
    title: "Save the videos you want to keep",
    subtitle: "Save classes, editing footage and videos you watch often. Choose quality, create subtitles and find clips by what was said.",
    primary: "Download for free",
    secondary: "View on GitHub",
    note: "Free to use. No account required. Your videos stay on your device.",
  },
  stage: { caption: "From pasting a link to saving a video and its transcript", replay: "Watch again" },
  sites: { lead: "Save videos from the sites you visit every day", more: "And thousands more" },
  showcase: {
    kicker: "One app, four pages",
    title: "Keep downloads and media organized",
    body: "This is the real interface. Switch pages, choose quality and watch progress right here. Every button works.",
    captions: {
      downloads: "Compare file sizes before downloading. See what is queued and what has finished.",
      library: "Downloads are organized automatically. Search transcripts, trim clips and convert files in one place.",
      agent: "Connect your AI tools in one click and review everything they do.",
      extension: "Choose video quality beside the player without switching windows.",
    },
    try: "Try it yourself",
  },
  tour: { next: "Next", end: "Keep exploring" },
  pick: {
    kicker: "Choose quality",
    title: "Know the file size before you download",
    body: "Paste a link to compare available sizes. Choose a quality yourself or let NexusVL start with the best one after a few seconds.",
  },
  login: {
    kicker: "Sign in once",
    title: "Download videos that need an account",
    body: "Some classes, higher quality options and saved videos require a sign-in. Sign in once in NexusVL, then download from that site as usual.",
  },
  reasons: {
    kicker: "Clear explanations",
    title: "Know why a download failed",
    body: "No cryptic errors. NexusVL explains when a site needs a sign-in, asks for verification or blocks your region, then shows what to do next.",
    fixed: "Signed in. Downloading again.",
  },
  library: {
    kicker: "Your Library",
    title: "Find the moment you remember",
    body: "Search for a word to find the clips where it was said. Trim, combine, subtitle or convert your videos in the same place.",
    chips: ["Search transcripts", "Convert", "Trim clips", "Combine", "Add subtitles", "Extract audio"],
  },
  speech: {
    kicker: "Create subtitles",
    title: "Transcribe videos on your device",
    body: "Create timed subtitles and a full transcript for talks without captions. Everything stays on your device; audio is never uploaded.",
    none: "No subtitles yet",
    working: "Transcribing",
    done: "Subtitles created",
  },
  live: {
    kicker: "Record a live stream",
    title: "Start recording while it is live",
    body: "Paste a link to a live stream and NexusVL will recognize it. Start from the current moment, stop when you have enough, and save it as a video.",
  },
  extension: {
    kicker: "Browser extension",
    title: "Download from the page you are watching",
    body: "Install the extension once. Download buttons appear beside videos, including streams. Choose a quality and save without copying links between windows.",
    points: ["Download beside the video", "Choose quality and watch progress", "Finished files appear in your Library"],
  },
  ai: {
    kicker: "Connect AI tools",
    title: "Let your AI assistant find and save videos",
    body: "Connect Claude or Cursor in one click. Ask it to download a video, find a quote or create subtitles. Review every action in the call history.",
    points: ["Connect when you need it", "Review every action", "Files stay on your computer"],
    log: [
      { did: "Downloaded a video", result: "Saved to the Library" },
      { did: "Created subtitles for the Sintel trailer", result: "Full transcript ready" },
      { did: "Found a clip mentioning dragon", result: "Clip opened in the Library" },
      { did: "Converted Big Buck Bunny to MP3", result: "Audio file exported" },
    ],
  },
  send: {
    kicker: "Ask AI about a video",
    title: "Get the key points without watching the whole video",
    body: "Click Send to AI to copy a transcript and key frames. Paste them into a chat and ask what the video covers.",
    script: "Transcript",
  },
  local: {
    kicker: "Stored on your device",
    title: "Your videos stay yours",
    body: "Open NexusVL and start saving. Videos, subtitles and search history stay on your device and are never uploaded.",
    points: ["No account required", "Save in formats that work with your apps", "Transcribe on your device"],
  },
  opensource: {
    kicker: "Free and open source",
    title: "Free to use, with source code in the open",
    body: "Every feature is free, with no ads or usage limits. The complete source code is available on GitHub.",
    link: "View source on GitHub",
  },
  future: { title: "More is on the way", points: ["More sites", "New download features", "Web version", "Better video preview and editing"] },
  final: {
    kicker: "Try NexusVL",
    title: "Save your next favorite video",
    subtitle: "No account needed. Paste a link and keep the videos you want on your device.",
    primary: "Download for free",
  },
  footer: {
    tagline: "Free video downloads and media organization for macOS, Windows, Linux, Android and iOS",
    legal: "Download only content you have the right to save and use. Follow each site's terms and local laws.",
    credits: "Demo footage comes from four Blender Foundation open movies: Big Buck Bunny, Sintel, Tears of Steel and Elephants Dream. Used under CC BY 3.0 (Elephants Dream under CC BY 2.5). © Blender Foundation.",
    github: "GitHub repository",
  },
  a11y: {
    nav: "Main navigation", sites: "Supported sites", screens: "Interface screenshots", footer: "Footer",
    screenAlt: "NexusVL {page} page", qualityDemo: "Quality selection example", lang: "Change language",
  },
  desk: {
    scroll: "Scroll to see how to save a video",
    steps: [
      "Copy a video link from the browser address bar",
      "Return to NexusVL; it recognizes the copied link",
      "Compare quality options and file sizes",
      "Choose 1080p and click Start now",
      "Finished downloads appear in your Library",
      "Open a video to convert, subtitle or trim it",
      "Now try the interface yourself",
    ],
    take: "Try it yourself", replay: "Watch again",
  },
  stack: {
    captions: [
      "Choose 1080p and click Start now",
      "Sign in to YouTube, then resume the download",
      "Open a failed download to see what happened",
      "Search for Sintel and open the video details",
      "Choose Speech to text and create subtitles",
      "Stop and save the live recording to Completed",
      "Choose Download in the browser extension",
      "Choose Cursor and add NexusVL to its settings",
      "Send a transcript and key frames to AI",
    ],
    take: "Try the app yourself",
  },
};

const examples: { text: string; tone: "warn" | "err"; action: string }[] = [
  { text: "Sign in to Instagram to watch this video", tone: "warn", action: "Sign in to Instagram" },
  { text: "YouTube needs a quick verification in your browser", tone: "warn", action: "Verify" },
  { text: "This video isn't available in your region", tone: "err", action: "Retry" },
  { text: "This video is copy-protected (DRM); NexusVL can't download it", tone: "err", action: "" },
];

const ui = { live: "This is a live stream in progress", biliGain: "Download 1080p and higher, including private videos" };

export const en = { ...written, reasons: { ...written.reasons, examples }, ui };
export type Copy = typeof en;

export let copy: Copy = en;
export function setCopy(value: Copy): void {
  copy = value;
}
