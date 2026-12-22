// The panel works like Beeline: type to filter or calculate, arrows to choose, Enter to open.
const input = document.getElementById("q");
const answer = document.getElementById("answer");
const rows = [...document.querySelectorAll("#results a")];
const none = document.getElementById("none");
let chosen = rows[0];

function choose(row) {
  chosen = row;
  for (const r of rows) r.classList.toggle("on", r === row);
}

// + - * / and brackets, parsed by hand; undefined when the text isn't a sum.
function calculate(text) {
  const parts = text.replace(/,/g, ".").match(/\d+(?:\.\d+)?|[-+*/()×÷]|\S/g) || [];
  let at = 0;
  const fail = () => { throw new Error("not a sum"); };
  const atom = () => {
    const part = parts[at++];
    if (part === "-") return -atom();
    if (part === "(") { const value = sum(); if (parts[at++] !== ")") fail(); return value; }
    return /^\d/.test(part || "") ? Number(part) : fail();
  };
  const product = () => {
    let value = atom();
    while (/^[*/×÷]$/.test(parts[at] || "")) value = /[*×]/.test(parts[at++]) ? value * atom() : value / atom();
    return value;
  };
  const sum = () => {
    let value = product();
    while (/^[-+]$/.test(parts[at] || "")) value = parts[at++] === "+" ? value + product() : value - product();
    return value;
  };
  try {
    const value = sum();
    return parts.length > 1 && at === parts.length && Number.isFinite(value) ? value : undefined;
  } catch { return undefined; }
}

function update() {
  const text = input.value.trim().toLowerCase();
  const value = calculate(text);
  answer.textContent = value === undefined ? "" : "= " + Number(value.toPrecision(12)).toLocaleString("en-US", { maximumFractionDigits: 10 });
  const words = text.split(/\s+/);
  for (const row of rows) {
    const about = (row.textContent + " " + row.dataset.words).toLowerCase();
    row.hidden = value === undefined && !words.every(word => about.includes(word));
  }
  const shown = rows.filter(row => !row.hidden);
  none.hidden = shown.length > 0;
  choose(value === undefined ? shown[0] : undefined);
}

input.addEventListener("input", update);
input.addEventListener("keydown", event => {
  const shown = rows.filter(row => !row.hidden);
  const step = { ArrowDown: 1, ArrowUp: -1 }[event.key];
  if (step && shown.length) {
    event.preventDefault();
    choose(shown[(shown.indexOf(chosen) + step + shown.length) % shown.length]);
  } else if (event.key === "Enter" && chosen) {
    chosen.click();
  } else if (event.key === "Escape") {
    input.value = "";
    update();
  }
});
for (const row of rows) {
  row.addEventListener("pointerenter", () => choose(row));
  row.addEventListener("focus", () => choose(row));
}
for (const button of document.querySelectorAll("[data-try]")) {
  button.addEventListener("click", () => { input.value = button.dataset.try; update(); input.focus(); });
}
if (matchMedia("(pointer: fine)").matches) input.focus({ preventScroll: true });

// Point the download at the newest release; the link in the page is the fallback.
const repository = "Scotchdopole/beeline";
fetch(`https://api.github.com/repos/${repository}/releases/latest`)
  .then(response => response.ok ? response.json() : Promise.reject())
  .then(release => {
    const setup = release.assets.find(asset => /^Beeline-Setup-[\d.]+\.exe$/.test(asset.name));
    if (!setup || !setup.browser_download_url.startsWith(`https://github.com/${repository}/releases/download/`)) return;
    document.getElementById("download").href = setup.browser_download_url;
    document.getElementById("version").textContent =
      `Version ${release.tag_name.replace(/^v/, "")} for Windows 11, ${(setup.size / 1048576).toFixed(1)} MB`;
  })
  .catch(() => {});
