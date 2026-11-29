

import { lang, t } from "@/i18n";
import { errText, invoke } from "@/lib/bridge";
import { notify } from "@/lib/notify";
import { getState, loadCategories } from "@/lib/store";
import type { Category } from "@/lib/types";


export type Estimate = { hasModel: boolean; host: string; model: string; vision: string; items: number; covers: number; speech: number; tokens: number; existing: number; userFiled: number };


export type PCat = { key: string; name: string; desc: string; count: number; samples: { id: number; title: string; thumb?: string | null }[]; id?: number | null; fixed: boolean };
export type Proposal = { categories: PCat[]; total: number; none: number; usage: { prompt: number; completion: number } };

export type Edit = { key: string; name?: string; desc?: string; into?: string; drop?: boolean };

export const categoryName = (id: number | null | undefined, cats: Category[] = getState().categories) => (id == null ? null : (cats.find((c) => c.id === id)?.name ?? null));


export async function setCategory(ids: number[], cat: number | null): Promise<boolean> {
  try {
    await invoke("asset_set_category", { ids, cat });
    loadCategories();
    return true;
  } catch (e) {
    notify(t("Couldn't move to category"), errText(e));
    return false;
  }
}


export async function setCategoryMany(ids: number[], cat: number | null) {
  if (!(await setCategory(ids, cat))) return false;
  const name = categoryName(cat);
  notify(name ? t("Moved {n} items to “{name}”", { n: ids.length, name }) : t("Moved {n} items to Uncategorized", { n: ids.length }));
  return true;
}


export async function saveCategory(name: string, id?: number, desc?: string): Promise<number | null> {
  try {
    const r = await invoke<number>("category_save", { id: id ?? null, name, desc: desc ?? null });
    await loadCategories();
    return r;
  } catch (e) {
    notify(id ? t("Couldn't rename") : t("Couldn't add the category"), errText(e));
    return null;
  }
}

export async function deleteCategory(c: Category) {
  try {
    await invoke("category_delete", { id: c.id });
    await loadCategories();
    notify(t("Deleted “{name}”", { name: c.name }), c.count ? t("Its {n} items went back to Uncategorized", { n: c.count }) : undefined);
  } catch (e) {
    notify(t("Couldn't delete"), errText(e));
  }
}

export async function mergeCategory(from: Category, into: Category) {
  try {
    await invoke("category_merge", { from: from.id, into: into.id });
    await loadCategories();
    notify(t("Merged “{from}” into “{into}”", { from: from.name, into: into.name }));
  } catch (e) {
    notify(t("Couldn't merge"), errText(e));
  }
}


export async function fileRest() {
  notify(t("Filing uncategorized items"), t("You'll get a notice when it's done"));
  try {
    const r = await invoke<{ filed: number; none: number }>("categorize_rest");
    await loadCategories();

    const note = [t("{n} items filed", { n: r.filed }), r.none ? t("{n} items are still uncategorized (no confident match)", { n: r.none }) : ""].filter(Boolean).join(t(", §legacy-e795cdc2"));
    notify(t("Filing done"), note);
  } catch (e) {
    const msg = errText(e);
    if (msg !== "CANCELLED") notify(t("Filing didn't finish"), msg.replace(/^[A-Z_]+: /, ""));
  }
}

export async function clearAiTags() {
  try {
    const n = await invoke<number>("ai_tags_clear");
    notify(n ? t("Removed {n} tags added by AI", { n }) : t("No tags added by AI"));
  } catch (e) {
    notify(t("Couldn't remove them"), errText(e));
  }
}


export function tokenText(n: number): string {
  const rounded = n < 10000 ? Math.ceil(n / 100) * 100 : Math.ceil(n / 1000) * 1000;
  return rounded.toLocaleString(lang());
}
