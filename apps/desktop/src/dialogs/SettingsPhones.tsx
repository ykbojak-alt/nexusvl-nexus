


//






import { RefreshIcon, SmartPhone01Icon, Unlink03Icon } from "@hugeicons/core-free-icons";
import { useEffect, useMemo, useRef, useState, type ReactNode } from "react";
import { encode } from "uqr";
import { Button } from "@/components/ui/button";
import { Switch } from "@/components/ui/switch";
import { t } from "@/i18n";
import { errText, invoke } from "@/lib/bridge";
import { clock, dayLabel, whenLabel } from "@/lib/format";
import { notify } from "@/lib/notify";
import { onEvent } from "@/lib/store";
import type { RemoteDevice, RemotePairing, RemoteStatus } from "@/lib/types";
import { Collapse, Countdown, Icon } from "@/parts";
import "./settings-phone.css";

export function Phones({ open }: { open: boolean }) {

  const [st, setSt] = useState<RemoteStatus | null | undefined>(undefined);
  const [busy, setBusy] = useState(false);
  const load = () =>
    invoke<RemoteStatus>("remote_status")
      .then(setSt)
      .catch(() => setSt(null));
  useEffect(() => {
    if (open) load();
  }, [open]);

  useEffect(() => onEvent("remote", () => void (open && load())), [open]);
  if (!st) return null;

  const toggle = (on: boolean) => {
    setBusy(true);
    invoke<RemoteStatus>("remote_enable", { on })
      .then(setSt)
      .catch((e) => {
        notify(on ? t("Couldn’t turn on") : t("Couldn’t turn off"), errText(e));
        load();
      })
      .finally(() => setBusy(false));
  };
  const revoke = (d: RemoteDevice) =>
    invoke<RemoteStatus>("remote_revoke", { id: d.id })
      .then((s) => {
        setSt(s);
        notify(t("Removed “{name}”", { name: d.name }), t("This phone needs to pair again to connect"));
      })
      .catch((e) => notify(t("Couldn’t remove"), errText(e)));

  return (
    <>
      <h3 className="cp-set-h">{t("Phones")}</h3>
      <p className="cp-set-p">{t("Use NexusVL on your phone to send links to this computer, watch progress and get finished files. Works only when the phone and the computer are on the same Wi-Fi.")}</p>
      <div className="cp-group">
        <div className="cp-set-sw">
          <Switch
            placement="end"
            label={t("Let phones connect to this computer")}
            description={st.error ? <span className="cp-phone-err">{t("Couldn’t turn on: {why}", { why: st.error })}</span> : t("Paired phones on the same Wi-Fi can add, pause and resume downloads. Phones can’t change settings or delete anything from the library")}
            checked={st.enabled && st.running}
            disabled={busy}
            onChange={(e) => toggle(e.target.checked)}
          />
          {                                                      }
          <Collapse open={st.running}>
            <p className="cp-phone-fw">{t("If macOS asks whether to allow NexusVL to accept incoming connections, choose Allow so your phone can connect")}</p>
          </Collapse>
        </div>
        <Collapse open={st.running}>
          <Pairing active={open && st.running} />
        </Collapse>
      </div>
      {st.devices.length > 0 && (
        <>
          <h3 className="cp-set-h">{t("Paired phones")}</h3>
          <div className="cp-group">
            {st.devices.map((d) => (
              <div className="cp-set-row cp-site cp-phone" key={d.id}>
                <div className="who">
                  <span className="ico" aria-hidden>
                    <Icon icon={SmartPhone01Icon} size={16} />
                  </span>
                  <div>
                    <b>
                      {d.name}
                      {d.online && <span className="st on">{t("Connected§legacy-365d1b9d")}</span>}
                    </b>
                    <small>{deviceNote(d)}</small>
                  </div>
                </div>
                <Button variant="ghost" size="sm" icon={<Icon icon={Unlink03Icon} size={14} />} onClick={() => revoke(d)}>
                  {t("Remove§legacy-6040f552")}
                </Button>
              </div>
            ))}
          </div>
        </>
      )}
    </>
  );
}


function deviceNote(d: RemoteDevice): string {
  const seen = d.online ? "" : d.lastSeen ? t("Last connected {when}", { when: whenLabel(d.lastSeen) }) : "";
  const paired = t("Paired {day}", { day: dayLabel(d.pairedAt) });
  return [seen, paired].filter(Boolean).join(" · ");
}



function Pairing({ active }: { active: boolean }) {
  const [p, setP] = useState<RemotePairing | null>(null);
  const [err, setErr] = useState<string | null>(null);
  const get = (refresh = false) =>
    invoke<RemotePairing>("remote_pairing", { refresh })
      .then((x) => {
        setP(x);
        setErr(null);
      })
      .catch((e) => setErr(errText(e)));
  useEffect(() => {
    if (active) get();
    else setP(null);
  }, [active]);

  useEffect(() => onEvent("remote", () => void (active && get())), [active]);

  useEffect(() => {
    if (!active || !p) return;
    const ms = p.expiresAt - Date.now();
    const timer = setTimeout(() => get(), Math.max(0, ms) + 300);
    return () => clearTimeout(timer);
  }, [active, p?.expiresAt]);


  const first = useRef<string | null>(null);
  if (p && first.current == null) first.current = p.uri;
  const fresh = !!p && p.uri !== first.current;

  if (err) return <div className="cp-pair cp-pair-msg">{err}</div>;
  if (!p) return <div className="cp-pair" aria-busy />;
  return (
    <div className="cp-pair">
      <div className="cp-qr" key={p.uri} data-fresh={fresh || undefined}>
        <Qr text={p.uri} />
      </div>
      <div className="cp-pair-side">
        <b>{t("Scan this QR code with your phone")}</b>
        <small>{t("On your phone, open NexusVL › Manage Computers › Add Computer")}</small>
        <div className="cp-pair-code">
          <span className="lbl">{t("Or enter this pairing code on your phone")}</span>
          {p.void ? (
            <span className="void">{t("The code was entered wrong 5 times and no longer works. The QR code still works, or get a new one")}</span>
          ) : (
            <Digits code={p.code} label={t("Pairing code")} />
          )}
        </div>
        <div className="cp-pair-foot">
          <Countdown key={p.expiresAt} until={p.expiresAt}>
            {(left) => t("New code in {time}", { time: clock(left) })}
          </Countdown>
          <Button variant="ghost" size="sm" icon={<Icon icon={RefreshIcon} size={14} />} onClick={() => get(true)}>
            {t("New code")}
          </Button>
        </div>
      </div>
    </div>
  );
}


function Digits({ code, label }: { code: string; label: string }): ReactNode {
  return (
    <span className="digits mono" role="text" aria-label={`${label} ${code.split("").join(" ")}`}>
      <span>{code.slice(0, 3)}</span>
      <span>{code.slice(3)}</span>
    </span>
  );
}


function Qr({ text }: { text: string }) {
  const q = useMemo(() => {
    const { data, size } = encode(text, { ecc: "M", border: 0 });
    let d = "";
    data.forEach((row, y) => {
      let x = 0;
      while (x < size) {
        if (!row[x]) {
          x++;
          continue;
        }

        let w = 1;
        while (x + w < size && row[x + w]) w++;
        d += `M${x} ${y}h${w}v1h-${w}z`;
        x += w;
      }
    });
    return { d, size };
  }, [text]);
  return (
    <svg viewBox={`0 0 ${q.size} ${q.size}`} shapeRendering="crispEdges" role="img" aria-label={t("QR code for pairing")}>
      <path d={q.d} fill="currentColor" />
    </svg>
  );
}
