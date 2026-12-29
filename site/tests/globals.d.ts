/** What `site/shared/facts.js` sets for the page. */
interface Window {
  FACTS: { version: string; repo: string; files: Record<string, string>; build: Record<string, string> };
  /** The open project of the small window, set by `site/theme.js` with each `board` event. */
  BOARD: { key: string; name: string; labels: [string, string][]; next: number; projects: string[]; open(i: number): void };
}

/** GSAP, from `site/shared/vendor/`. */
declare const gsap: any;
declare const ScrollTrigger: any;
