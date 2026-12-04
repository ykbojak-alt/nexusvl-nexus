

import {
  AiBrain01Icon,
  CheckmarkSquare02Icon,
  ClapperboardIcon,
  ClosedCaptionIcon,
  Copy01Icon,
  Delete02Icon,
  Download04Icon,
  Exchange01Icon,
  Folder01Icon,
  Globe02Icon,
  Link01Icon,
  ScissorIcon,
  SquareArrowUpRight02Icon,
  Cancel01Icon,
} from "@hugeicons/core-free-icons";
import type { DropdownMenuItem } from "@/components/ui/dropdown-menu";
import { t } from "@/i18n";
import { copyLink, copyPath, moveToTrash, openFile, openInEditor, openSource, redownload, REVEAL, revealFile, shareToAI } from "./act";
import { isImage, isMedia, isWeb, sourceUrl, type Asset } from "./model";

export type Tool = "convert" | "subtitle" | "trim";

export type MenuHandlers = {

  tool?: (a: Asset, t: Tool) => void;
  /** Open the asset in the editor (wrap into an editor project). Video/audio/image. */
  openInEditor?: (a: Asset) => void;

  pick?: (a: Asset) => void;
  picked?: boolean;
  askTrash: (a: Asset) => void;
  askRemove: (a: Asset) => void;
};


export function assetMenu(a: Asset, h: MenuHandlers): DropdownMenuItem[] {
  const url = sourceUrl(a);
  const src: DropdownMenuItem[] = url
    ? [
        { label: t("Copy source link"), icon: Link01Icon, divider: true, onSelect: () => copyLink(a) },
        { label: t("Open source in browser"), icon: Globe02Icon, onSelect: () => openSource(a) },
      ]
    : [];
  const pick: DropdownMenuItem[] = h.pick ? [{ label: h.picked ? t("Deselect") : t("Select"), icon: h.picked ? Cancel01Icon : CheckmarkSquare02Icon, divider: true, onSelect: () => h.pick!(a) }] : [];


  if (!a.exists)
    return [
      ...(url ? [{ label: t("Download again"), icon: Download04Icon, onSelect: () => redownload(a) }, ...src] : []),
      ...pick,
      { label: t("Remove from Library"), icon: Delete02Icon, danger: true, divider: !!url || !!pick.length, onSelect: () => h.askRemove(a) },
    ];

  const tools: DropdownMenuItem[] = h.tool && !isWeb(a)
    ? [
        { label: t("Convert format…"), icon: Exchange01Icon, divider: true, onSelect: () => h.tool!(a, "convert") },
        ...(isMedia(a)
          ? [
              { label: t("Subtitles…"), icon: ClosedCaptionIcon, onSelect: () => h.tool!(a, "subtitle") },
              { label: t("Trim…"), icon: ScissorIcon, onSelect: () => h.tool!(a, "trim") },
            ]
          : []),
      ]
    : [];

  // Video/audio can be opened in the editor (wrapped into a project). Images are
  // NOT: `editor_project_from_asset` rejects anything but video/audio (F-2), so
  // the item stays hidden for images rather than failing on click.
  // Defaults to the shared act(openInEditor) unless the caller overrides it.
  const openEditor = h.openInEditor ?? openInEditor;
  const editorItem: DropdownMenuItem[] =
    (a.type === "video" || a.type === "audio")
      ? [{ label: t("Open in editor"), icon: ClapperboardIcon, divider: true, onSelect: () => openEditor(a) }]
      : [];

  return [
    ...editorItem,
    { label: isWeb(a) ? t("Open in browser§legacy-bfcf57d4") : t("Open with default app"), icon: SquareArrowUpRight02Icon, onSelect: () => openFile(a) },
    { label: t(REVEAL), icon: Folder01Icon, onSelect: () => revealFile(a) },
    ...(!isImage(a) && !isWeb(a) ? [{ label: t("Send to AI"), description: t("Copies the transcript and key frames"), icon: AiBrain01Icon, onSelect: () => shareToAI(a) }] : []),
    ...tools,
    ...(a.type === "video" ? [{ label: t("Open in player"), icon: ScissorIcon, onSelect: () => window.location.hash = `#/player?asset=${a.id}` }] : []),
    ...src,
    { label: t("Copy file path"), icon: Copy01Icon, divider: !url, onSelect: () => copyPath(a) },
    ...pick,
    { label: t("Remove from Library"), description: t("The file stays where it is"), icon: Cancel01Icon, divider: true, onSelect: () => h.askRemove(a) },
    { label: moveToTrash(), icon: Delete02Icon, danger: true, onSelect: () => h.askTrash(a) },
  ];
}
