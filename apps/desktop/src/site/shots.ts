

import { lang, slugOf } from "./i18n";

const SHOT_URLS = import.meta.glob<string>("./img/shots/*/*.jpg", { eager: true, query: "?url", import: "default" });


export const shotOf = (name: string) => SHOT_URLS[`./img/shots/${slugOf(lang())}/${name}.jpg`] ?? SHOT_URLS[`./img/shots/en/${name}.jpg`]!;
