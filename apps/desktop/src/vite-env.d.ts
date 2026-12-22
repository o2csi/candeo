/// <reference types="vite/client" />

/** The version, and the commit outside a release (`vite.config.ts`). */
declare const __BUILD__: string;

declare module "*.vue" {
  import type { DefineComponent } from "vue";
  const component: DefineComponent<{}, {}, any>;
  export default component;
}
