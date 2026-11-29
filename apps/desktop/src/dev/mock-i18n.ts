export function localizer(_code: string | null): <V>(v: V) => V {
  return <V,>(value: V) => value;
}
