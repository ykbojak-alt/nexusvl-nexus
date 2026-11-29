
import { useEffect, useLayoutEffect, useState, type DependencyList, type RefObject } from "react";


export function useDelayed(on: boolean, ms = 300): boolean {
  const [v, setV] = useState(false);
  useEffect(() => {
    if (!on) {
      setV(false);
      return;
    }
    const t = setTimeout(() => setV(true), ms);
    return () => clearTimeout(t);
  }, [on, ms]);
  return v;
}


export function useMinute(active: boolean): number {
  const [n, setN] = useState(0);
  useEffect(() => {
    if (!active) return;
    const t = setInterval(() => setN((x) => x + 1), 60_000);
    return () => clearInterval(t);
  }, [active]);
  return n;
}



export function useWideEnough(ref: RefObject<HTMLElement | null>, min: number, deps: DependencyList = [], guess?: () => boolean): boolean {
  const [ok, setOk] = useState(() => (guess ? guess() : true));
  useLayoutEffect(() => {
    const el = ref.current;
    if (!el) return;
    setOk(el.getBoundingClientRect().width >= min);
    const ro = new ResizeObserver(([e]) => setOk(e.contentRect.width >= min));
    ro.observe(el);
    return () => ro.disconnect();
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [min, ...deps]);
  return ok;
}
