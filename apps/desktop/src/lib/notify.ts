
import { toast } from "sonner";

export type ToastAction = { label: string; run: () => void };


export function notify(title: string, desc?: string, action?: ToastAction, opts?: { duration?: number; id?: string | number }) {
  return toast(title, {
    description: desc,
    action: action ? { label: action.label, onClick: action.run } : undefined,
    ...opts,
  });
}

export const dismiss = (id?: string | number) => toast.dismiss(id);
