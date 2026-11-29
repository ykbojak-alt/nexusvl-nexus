
import { StrictMode } from "react";
import { createRoot } from "react-dom/client";
import "@/theme.css";
import { loadAndSetLang, parseLang, setCatalogs } from "@/i18n";
import { inExtension, send, setup } from "../bridge";
import { AiClone } from "./AiClone";
import "./ai.css";

setCatalogs(import.meta.glob("../../i18n/locales/*/{common,popup}.json", { import: "default" }));

async function pickLang() {
  const code = inExtension ? await send<string>({ t: "lang" }).catch(() => null) : new URLSearchParams(location.search).get("lang") || "en";
  await loadAndSetLang(parseLang(code) ?? parseLang(navigator.language) ?? "en");
}

setup()
  .then(pickLang)
  .catch((e) => console.error(e))
  .finally(() =>
    createRoot(document.getElementById("root")!).render(
      <StrictMode>
        <AiClone />
      </StrictMode>,
    ),
  );
