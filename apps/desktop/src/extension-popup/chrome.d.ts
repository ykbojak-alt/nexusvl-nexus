

declare namespace chrome {
  namespace runtime {
    const id: string | undefined;
    function sendMessage<T = unknown>(message: unknown): Promise<T>;
  }
  namespace tabs {
    type Tab = { id?: number; url?: string; title?: string; favIconUrl?: string };
    function query(q: { active?: boolean; currentWindow?: boolean }): Promise<Tab[]>;
    function sendMessage(tabId: number, message: unknown): Promise<unknown>;
    function create(p: { url: string }): Promise<Tab>;
  }
}
