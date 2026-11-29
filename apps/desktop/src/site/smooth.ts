







import Lenis from "lenis";

const LENIS_OPTIONS = {
  lerp: 0.06,
  orientation: "vertical" as const,
  gestureOrientation: "vertical" as const,
  smoothWheel: true,
  wheelMultiplier: 0.45,
  touchMultiplier: 1,
};

const GLIDE = { duration: 1.6, easing: (t: number) => Math.min(1, 1.001 - Math.pow(2, -10 * t)) };

let lenis: Lenis | null = null;

const offsetOf = (el: HTMLElement) => (el.hasAttribute("data-exact") ? 0 : -80);


export function scrollToTarget(target: HTMLElement | number, offset?: number) {
  const off = offset ?? (typeof target === "number" ? 0 : offsetOf(target));
  if (lenis) {
    lenis.scrollTo(target, { offset: off, ...GLIDE });
    return;
  }
  const y = typeof target === "number" ? target : target.getBoundingClientRect().top + window.scrollY;
  window.scrollTo({ top: y + off });
}

export function startSmoothScroll(): () => void {
  if (window.matchMedia("(prefers-reduced-motion: reduce)").matches) return () => {};
  lenis = new Lenis(LENIS_OPTIONS);
  let raf = 0;
  const loop = (t: number) => {
    lenis?.raf(t);
    raf = requestAnimationFrame(loop);
  };
  raf = requestAnimationFrame(loop);
  const onClick = (e: MouseEvent) => {
    const a = (e.target as HTMLElement).closest?.('a[href^="#"]');
    const href = a?.getAttribute("href");
    if (!href || href === "#") return;
    const el = document.querySelector<HTMLElement>(href);
    if (!el) return;
    e.preventDefault();
    scrollToTarget(el);
  };
  document.addEventListener("click", onClick);
  return () => {
    cancelAnimationFrame(raf);
    document.removeEventListener("click", onClick);
    lenis?.destroy();
    lenis = null;
  };
}
