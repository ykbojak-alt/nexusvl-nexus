






import { N_, type Key } from "@/i18n";
import { platform } from "./bridge";

export const isMac = platform === "mac";


export function shortcut(key: string, opts?: { shift?: boolean }): string {
  if (isMac) return `${opts?.shift ? "⇧" : ""}⌘${key}`;
  return `Ctrl+${opts?.shift ? "Shift+" : ""}${key}`;
}


export function modKey(e: { metaKey: boolean; ctrlKey: boolean }): boolean {
  return isMac ? e.metaKey || e.ctrlKey : e.ctrlKey && !e.metaKey;
}


export const REVEAL: Key = platform === "mac" ? N_("Show in Finder") : platform === "win" ? N_("Show in File Explorer") : N_("Show in File Manager");


export const TRASH: Key = platform === "mac" ? N_("Trash§legacy-a9ca8151") : platform === "win" ? N_("Recycle Bin") : N_("Trash§legacy-dbd65e77");


export const MOVIES_CAPTAE: Key = isMac ? N_("Movies › NexusVL") : N_("Videos › NexusVL");
