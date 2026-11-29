


import type { ReactNode } from "react";

export function Topbar({ title, sub, mid, end }: { title: ReactNode; sub?: ReactNode; mid?: ReactNode; end?: ReactNode }) {
  return (
    <header className="cp-topbar" data-tauri-drag-region>
      <h1 data-tauri-drag-region>{title}</h1>
      {sub != null && sub !== "" && (
        <span className="sub" data-tauri-drag-region>
          {sub}
        </span>
      )}
      {mid && <div className="mid">{mid}</div>}
      <div className="end" data-tauri-drag-region>
        {end}
      </div>
    </header>
  );
}
