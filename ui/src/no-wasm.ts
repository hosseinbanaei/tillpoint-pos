// Stands in for the WebAssembly package outside the browser demo build; see vite.config.ts.
export default async function init(): Promise<void> {}
export function rpc(_body: string): string {
  throw new Error("this build has no in-browser core");
}
