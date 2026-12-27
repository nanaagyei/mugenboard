/** What `site/shared/facts.js` sets for the page. */
interface Window {
  FACTS: { version: string; repo: string; files: Record<string, string>; build: Record<string, string> };
}
