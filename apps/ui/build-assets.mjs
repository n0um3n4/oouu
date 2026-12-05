import { copyFile, readFile, readdir, writeFile } from "node:fs/promises";

for (const file of ["styles.css", "brand.png"]) {
  await copyFile(new URL(file, import.meta.url), new URL(`dist/${file}`, import.meta.url));
}

const icons = new URL("icons/", import.meta.url);
const symbols = [];
for (const file of (await readdir(icons)).sort()) {
  if (!file.endsWith(".svg")) continue;
  const svg = await readFile(new URL(file, icons), "utf8");
  const drawing = svg.match(/^<svg[^>]*>([\s\S]+)<\/svg>\s*$/)?.[1];
  if (!drawing) throw new Error(`Invalid Heroicon ${file}`);
  symbols.push(`<symbol id="icon-${file.slice(0, -4)}" viewBox="0 0 24 24">${drawing}</symbol>`);
}
const html = await readFile(new URL("index.html", import.meta.url), "utf8");
await writeFile(new URL("dist/index.html", import.meta.url), html.replace(
  "<!-- Heroicons -->",
  `<svg class="icon-library" aria-hidden="true" xmlns="http://www.w3.org/2000/svg">${symbols.join("")}</svg>`,
));
