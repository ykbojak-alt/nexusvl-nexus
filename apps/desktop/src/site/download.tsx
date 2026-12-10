







import { useEffect, useState, type ReactNode } from "react";
import { ArrowRight02Icon } from "@hugeicons/core-free-icons";
import { lang, type Lang } from "@/i18n";
import { bytes } from "@/lib/format";
import { Icon } from "@/parts";
import { LinkButton } from "./bits";
import { copy, RELEASES } from "./copy";
import { fetchLatestRelease, installersOf, type Format, type Installer, type Os, type Release } from "./release";

declare const __CAPTAE_RELEASE__: Release | null;

const BUILT: Release | null = typeof __CAPTAE_RELEASE__ === "undefined" ? null : __CAPTAE_RELEASE__;




let asked: Promise<Release | null> | null = null;
let answer: Release | null = null;

function useLatestRelease(): Release | null {
  const [release, setRelease] = useState<Release | null>(() => answer ?? BUILT);
  useEffect(() => {
    let live = true;
    asked ??= fetchLatestRelease().then((r) => (answer = r));
    void asked.then((r) => {
      if (live && r) setRelease(r);
    });
    return () => {
      live = false;
    };
  }, []);
  return release;
}


function detectOs(): Os | null {
  const ua = navigator.userAgent;
  const platform = (navigator as Navigator & { userAgentData?: { platform?: string } }).userAgentData?.platform || navigator.platform || "";
  if (/iPhone|iPad|iPod|Android|CrOS/i.test(ua)) return null;
  if (/mac/i.test(platform) || /Macintosh/.test(ua)) return navigator.maxTouchPoints > 1 ? null : "mac";
  if (/win/i.test(platform) || /Windows/.test(ua)) return "win";
  if (/linux/i.test(platform) || /Linux|X11/.test(ua)) return "linux";
  return null;
}



type Labels = {

  button: string;

  version: string;

  notes: string;
  appleSilicon: string;
  intel: string;
  x64: string;
  arm64: string;

  deb: string;
  rpm: string;
  appimage: string;

  list: string;
};

// The marketing site ships copy for en + ru only; every other UI language
// falls back to the English labels (typed partial so adding UI languages
// doesn't force site translations).
const LABELS: Partial<Record<Lang, Labels>> = {
  en: { button: "Download", version: "Version {v}", notes: "Release notes and checksums", appleSilicon: "Apple silicon", intel: "Intel", x64: "64-bit", arm64: "ARM", deb: "Ubuntu, Debian", rpm: "Fedora, openSUSE", appimage: "Other distros", list: "Installers" },
  ru: { button: "Скачать", version: "Версия {v}", notes: "Список изменений и контрольные суммы", appleSilicon: "Чип Apple", intel: "Intel", x64: "64-разрядная версия", arm64: "ARM", deb: "Ubuntu, Debian", rpm: "Fedora, openSUSE", appimage: "Другие дистрибутивы", list: "Установщики" },
};

const OS_NAME: Record<Os, string> = { mac: "macOS", win: "Windows", linux: "Linux" };
const FORMAT_NAME: Record<Format, string> = { dmg: ".dmg", exe: ".exe", msi: ".msi", deb: ".deb", rpm: ".rpm", appimage: "AppImage" };



function detailOf(x: Installer, l: Labels): string {
  const hint = x.format === "deb" || x.format === "rpm" || x.format === "appimage" ? l[x.format] : "";
  const arch =
    x.arch === "arm64" ? (x.os === "mac" ? l.appleSilicon : l.arm64)
    : x.arch === "x64" ? (x.os === "mac" ? l.intel : x.os === "win" ? l.x64 : "")
    : "";

  return [hint, arch, FORMAT_NAME[x.format], bytes(x.size).replace(" ", " ")].filter(Boolean).join(" · ");
}


function dateOf(iso: string, l: Lang): string {
  const d = new Date(iso);
  return isNaN(d.getTime()) ? "" : new Intl.DateTimeFormat(l, { dateStyle: "long" }).format(d);
}



export function Downloads(): ReactNode {
  const release = useLatestRelease();
  const [os] = useState(detectOs);
  const list = release ? installersOf(release) : [];
  if (!release || !list.length) return <LinkButton href={RELEASES}>{copy.final.primary}</LinkButton>;
  const l = lang();
  const words = LABELS[l] ?? LABELS.en!;
  const mine = list.find((x) => x.os === os);
  const meta = [words.version.replace("{v}", release.tag.replace(/^v/, "")), dateOf(release.published, l)].filter(Boolean).join(" · ");
  return (
    <div className="site-dl">
      <ul className="site-dl-list" aria-label={words.list}>
        {list.map((x) => {
          const detail = detailOf(x, words);
          return (
            <li className="site-dl-row" key={x.name}>
              <div className="site-dl-text">
                <span className="site-dl-os">{OS_NAME[x.os]}</span>
                <span className="site-dl-meta">{detail}</span>
              </div>
              <LinkButton href={x.url} size="sm" variant={x === mine ? "primary" : "secondary"} label={`${words.button} ${OS_NAME[x.os]} · ${detail}`}>
                {words.button}
              </LinkButton>
            </li>
          );
        })}
      </ul>
      <p className="site-dl-foot">
        <span>{meta}</span>
        <a className="site-arrow-link" href={release.page} target="_blank" rel="noreferrer">
          {words.notes}
          <Icon icon={ArrowRight02Icon} size={14} />
        </a>
      </p>
    </div>
  );
}
