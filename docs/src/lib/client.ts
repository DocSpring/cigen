// Browser behaviour for every page: theme toggle, copy buttons and the ⌘K palette.

type PaletteItem = {
  title: string;
  detail: string;
  group: string;
  href: string;
};

const COPIED_MESSAGE_MS = 1600;
const WHITESPACE = /\s+/;
const root = document.documentElement;

function setThemeLabel(button: HTMLElement): void {
  const next = root.dataset.theme === "dark" ? "light" : "dark";
  button.setAttribute("aria-label", `Switch to ${next} theme`);
}

for (const button of document.querySelectorAll<HTMLElement>(
  "[data-theme-toggle]"
)) {
  setThemeLabel(button);
  button.addEventListener("click", () => {
    const theme = root.dataset.theme === "dark" ? "light" : "dark";
    root.dataset.theme = theme;
    localStorage.setItem("cigen-theme", theme);
    setThemeLabel(button);
  });
}

for (const button of document.querySelectorAll<HTMLButtonElement>(
  "[data-copy]"
)) {
  button.addEventListener("click", async () => {
    const text = button.dataset.copy ?? "";
    try {
      await navigator.clipboard.writeText(text);
      button.dataset.state = "done";
      button.textContent = "Copied";
    } catch {
      button.dataset.state = "error";
      button.textContent = "Select and copy";
    }
    setTimeout(() => {
      delete button.dataset.state;
      button.textContent = "Copy";
    }, COPIED_MESSAGE_MS);
  });
}

const palette = document.querySelector<HTMLElement>("[data-palette]");
const input = document.querySelector<HTMLInputElement>("[data-palette-input]");
const list = document.querySelector<HTMLUListElement>("[data-palette-list]");
const empty = document.querySelector<HTMLElement>("[data-palette-empty]");
const items: PaletteItem[] = JSON.parse(
  document.getElementById("palette-data")?.textContent ?? "[]"
);
const isMac = /Mac|iPhone|iPad/.test(navigator.platform);
let selected = 0;
let shown: PaletteItem[] = items;
let returnFocus: HTMLElement | null = null;

for (const key of document.querySelectorAll<HTMLElement>(
  "[data-palette-key]"
)) {
  key.textContent = isMac ? "⌘K" : "Ctrl K";
}

function render(): void {
  if (!(list && empty)) {
    return;
  }
  list.replaceChildren(
    ...shown.map((item, index) => {
      const li = document.createElement("li");
      li.setAttribute("role", "option");
      li.id = `palette-option-${index}`;
      li.setAttribute("aria-selected", String(index === selected));
      const link = document.createElement("a");
      link.href = item.href;
      link.tabIndex = -1;
      const title = document.createElement("span");
      title.className = "palette__title";
      title.textContent = item.title;
      const detail = document.createElement("span");
      detail.className = "palette__detail";
      detail.textContent = item.detail;
      const group = document.createElement("span");
      group.className = "palette__group";
      group.textContent = item.group;
      link.append(title, detail, group);
      li.append(link);
      li.addEventListener("mousemove", () => {
        if (selected !== index) {
          selected = index;
          render();
        }
      });
      return li;
    })
  );
  empty.hidden = shown.length > 0;
  input?.setAttribute(
    "aria-activedescendant",
    shown.length ? `palette-option-${selected}` : ""
  );
  list
    .querySelector('[aria-selected="true"]')
    ?.scrollIntoView({ block: "nearest" });
}

function filter(query: string): void {
  const words = query.toLowerCase().split(WHITESPACE).filter(Boolean);
  shown = items.filter((item) => {
    const text = `${item.title} ${item.detail} ${item.group}`.toLowerCase();
    return words.every((word) => text.includes(word));
  });
  selected = 0;
  render();
}

function open(): void {
  if (!(palette && input)) {
    return;
  }
  returnFocus =
    document.activeElement instanceof HTMLElement
      ? document.activeElement
      : null;
  palette.hidden = false;
  input.value = "";
  filter("");
  input.focus();
}

function close(): void {
  if (!palette || palette.hidden) {
    return;
  }
  palette.hidden = true;
  returnFocus?.focus();
}

for (const button of document.querySelectorAll("[data-palette-open]")) {
  button.addEventListener("click", open);
}
for (const backdrop of document.querySelectorAll("[data-palette-close]")) {
  backdrop.addEventListener("click", close);
}
input?.addEventListener("input", () => filter(input.value));

document.addEventListener("keydown", (event) => {
  if ((event.metaKey || event.ctrlKey) && event.key.toLowerCase() === "k") {
    event.preventDefault();
    palette?.hidden ? open() : close();
    return;
  }
  if (!palette || palette.hidden) {
    return;
  }
  if (event.key === "Escape") {
    close();
  } else if (event.key === "ArrowDown" || event.key === "ArrowUp") {
    event.preventDefault();
    const step = event.key === "ArrowDown" ? 1 : -1;
    selected = (selected + step + shown.length) % Math.max(shown.length, 1);
    render();
  } else if (event.key === "Enter" && shown[selected]) {
    window.location.href = shown[selected].href;
  } else if (event.key === "Tab") {
    event.preventDefault();
    input?.focus();
  }
});

export {};
