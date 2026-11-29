






//


import { StrictMode, type CSSProperties } from "react";
import { createRoot } from "react-dom/client";
import { ArrowRight02Icon } from "@hugeicons/core-free-icons";
import "@/theme.css";
import "./dmg.css";
import { Icon } from "@/parts";
import layout from "../../src-tauri/dmg/layout.json";
import sintel1 from "@/assets/img/onboarding/sintel-1.jpg";
import tos1 from "@/assets/img/onboarding/tos-01.jpg";
import bbb from "@/assets/img/onboarding/bbb-frank.jpg";
import sintel3 from "./img/sintel-3.jpg";
import tos5 from "./img/tos-05.jpg";


const STRIP = [

  { src: tos5, spot: "0% 40%" },
  { src: sintel3, spot: "45% 45%" },
  { src: bbb, spot: "55% 55%" },
  { src: tos1, spot: "50% 50%" },
  { src: sintel1, spot: "35% 40%" },
];

function DmgBackground() {
  const { window: win, titleBar, iconSize, app, applications, dock } = layout;
  const vars = {
    "--w": `${win.width}px`,
    "--h": `${win.height}px`,
    "--bleed": `${titleBar}px`,
    "--icon-y": `${app.y}px`,
    "--arrow-x": `${(app.x + applications.x) / 2}px`,
    "--icon": `${iconSize}px`,
    "--dock-x": `${dock.x}px`,
    "--dock-y": `${dock.y}px`,
    "--dock-w": `${dock.width}px`,
    "--dock-h": `${dock.height}px`,
  } as CSSProperties;
  return (
    <div className="dmg" style={vars}>
      <header className="dmg-head">
        <h1>Drag NexusVL to Applications</h1>
        <p>Download, organize and transcribe, all on your own Mac</p>
      </header>
      <div className="dmg-strip" aria-hidden>
        {STRIP.map((s, k) => (
          <img key={k} src={s.src} alt="" style={{ objectPosition: s.spot }} />
        ))}
      </div>
      <div className="dmg-dock glass" />
      <div className="dmg-arrow">
        <Icon icon={ArrowRight02Icon} size={40} stroke={1.2} />
      </div>
    </div>
  );
}

createRoot(document.getElementById("root")!).render(
  <StrictMode>
    <DmgBackground />
  </StrictMode>,
);
