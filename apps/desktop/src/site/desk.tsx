


import { useEffect, useState, type CSSProperties, type ReactNode } from "react";
import { GithubIcon } from "@hugeicons/core-free-icons";
import { LinkButton } from "./bits";
import { copy, GITHUB } from "./copy";
import { shotOf } from "./shots";

function Hello() {
  const h = copy.hero;
  return (
    <>
      <p className="site-eyebrow site-in" style={{ "--d": "0ms" } as CSSProperties}>
        {h.eyebrow}
      </p>
      <h1 className="site-in" style={{ "--d": "70ms" } as CSSProperties}>
        {h.title}
      </h1>
      <p className="site-lede site-in" style={{ "--d": "160ms" } as CSSProperties}>
        {h.subtitle}
      </p>
      <div className="site-cta site-in" style={{ "--d": "250ms" } as CSSProperties}>
        {                                                                      }
        <LinkButton href="#get">{h.primary}</LinkButton>
        <LinkButton href={GITHUB} variant="secondary" icon={GithubIcon} external>
          {h.secondary}
        </LinkButton>
      </div>
      <p className="site-note site-in" style={{ "--d": "310ms" } as CSSProperties}>
        {h.note}
      </p>
    </>
  );
}


function Narrow() {
  return (
    <section className="site-hero" id="top">
      <Hello />
      <div className="desk-narrow-shot site-in" style={{ "--d": "400ms" } as CSSProperties}>
        <img src={shotOf("downloads")} alt={copy.a11y.screenAlt.replace("{page}", "NexusVL")} decoding="async" />
      </div>
    </section>
  );
}

const WIDE = "(min-width: 1001px) and (min-height: 640px)";

export function Desk(): ReactNode {
  const [wide, setWide] = useState(() => matchMedia(WIDE).matches);
  useEffect(() => {
    const m = matchMedia(WIDE);
    const on = () => setWide(m.matches);
    m.addEventListener("change", on);
    return () => m.removeEventListener("change", on);
  }, []);
  return wide ? (
    <section className="site-hero" id="top">
      <Hello />
    </section>
  ) : (
    <Narrow />
  );
}
