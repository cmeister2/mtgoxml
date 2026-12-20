import { renderText } from "./format.js";
import { searchKey } from "./search.js";

const gallery = document.querySelector("#gallery");
const filters = document.querySelector("#filters");
const { q, type, sort } = filters.elements;
const dialog = document.querySelector("dialog");
const portrait = document.querySelector("#portrait");
const retryArt = document.querySelector("#retry-art");
const animate = document.querySelector("#animate");
const previewStatus = document.querySelector("#preview-status");
const names = new Intl.Collator("en", { numeric: true, sensitivity: "base" });
const entries = [];
let results = [];
let selected = 0;

/** Keep the caption and card link available if the CDN has no image. */
function prepare(item) {
  const link = item.querySelector("a");
  link.setAttribute("aria-haspopup", "dialog");
  const image = item.querySelector("img");
  if (image) {
    image.onerror = () => image.replaceWith("Artwork unavailable");
    if (image.complete && !image.naturalWidth) image.onerror();
  }
  const { id, artist, rules, animated } = item.dataset;
  const title = item.querySelector(".name").textContent;
  const name = new URLSearchParams(link.hash.slice(1)).get("name");
  const categories = ["all", rules ? "rules" : "cosmetic"];
  if (animated !== undefined) categories.push("animated");
  return { item, link, image, title, categories, key: searchKey(`${name} ${artist || ""} ${id}`) };
}

/** Filter counts follow the search. Animated avatars can also be cosmetic. */
function filter() {
  const query = searchKey(q.value);
  const found = entries.filter((entry) => entry.key.includes(query));
  for (const choice of type) {
    const count = found.filter((entry) => entry.categories.includes(choice.value)).length;
    choice.parentElement.querySelector("span").textContent = count.toLocaleString();
  }
  results = found.filter((entry) => entry.categories.includes(type.value));
  if (sort.value === "name" || sort.value === "descending") {
    results.sort((a, b) => names.compare(a.title, b.title));
  }
  if (sort.value === "reverse" || sort.value === "descending") results.reverse();
  document.querySelector("#status").textContent =
    `${results.length} matching Vanguard${results.length === 1 ? "" : "s"}.`;
  document.querySelector("#empty").hidden = results.length !== 0;

  // Keep the server-rendered grid in place until the selection or order changes.
  if (gallery.childElementCount !== results.length ||
      results.some(({ item }, index) => gallery.children[index] !== item)) {
    gallery.replaceChildren(...results.map(({ item }) => item));
  }
  // A shared search URL can put any portrait first.
  const firstImage = gallery.querySelector("img");
  if (firstImage) {
    firstImage.fetchPriority = "high";
    firstImage.loading = "eager";
  }
  const url = new URL(location.href);
  url.search = "";
  if (q.value) url.searchParams.set("q", q.value);
  if (type.value !== "all") url.searchParams.set("type", type.value);
  if (sort.value !== "id") url.searchParams.set("sort", sort.value);
  history.replaceState(null, "", url);
}

/** Only request a WebP when the visitor explicitly starts playback. */
function showArt(playing) {
  const { item, title, image: thumbnail } = results[selected];
  const { animated, preview } = item.dataset;
  const src = playing ? preview : thumbnail?.src;
  retryArt.hidden = true;
  animate.hidden = !preview;
  animate.textContent = playing ? "Show still" : "Play animation";
  animate.onclick = () => showArt(!playing);
  previewStatus.textContent = animated !== undefined && !preview ? "Animation preview unavailable." : "";
  if (!src) {
    portrait.textContent = "Artwork unavailable";
    return;
  }
  if (playing) previewStatus.textContent = "Loading animation…";
  const image = new Image(256, 210);
  image.alt = `${title} artwork`;
  image.onload = () => {
    if (playing && portrait.contains(image)) previewStatus.textContent = "";
    if (!playing && !item.contains(thumbnail)) {
      // Restore a failed thumbnail when the viewer can reach the CDN again.
      item.querySelector(".art").replaceChildren(thumbnail);
      thumbnail.src = src;
    }
  };
  image.onerror = () => {
    // A late response must not replace the next Vanguard's portrait.
    if (!portrait.contains(image)) return;
    if (playing) {
      showArt(false);
      previewStatus.textContent = "Animation unavailable.";
    } else {
      portrait.textContent = "Artwork unavailable";
      retryArt.hidden = false;
    }
  };
  portrait.replaceChildren(image);
  image.src = src;
}

/** Step through the whole filtered selection without loading catalog shards. */
function view(index) {
  selected = (index + results.length) % results.length;
  const { item, title, link } = results[selected];
  const { id, artist, set, rules } = item.dataset;
  document.querySelector("#title").textContent = title;
  document.querySelector("#position").textContent = `${selected + 1} of ${results.length}`;
  document.querySelector("#back").disabled = results.length === 1;
  document.querySelector("#forward").disabled = results.length === 1;
  document.querySelector("#credit").textContent =
    [`MTGO ID ${id}`, set, artist && `Art by ${artist}`].filter(Boolean).join(" / ");
  document.querySelector("#card-link").href = link.href;
  document.querySelector("#changes").replaceChildren(
    ...Array.from(item.querySelectorAll(".change"), (change) => change.cloneNode(true)),
  );
  renderText(document.querySelector("#rules"), rules || "Cosmetic avatar. No gameplay rules.");
  showArt(false);
  if (!dialog.open) dialog.showModal();
  dialog.scrollTop = 0;
}

if (gallery) {
  for (const item of gallery.children) entries.push(prepare(item));
  const params = new URLSearchParams(location.search);
  q.value = params.get("q") || "";
  type.value = params.get("type") || "all";
  sort.value = params.get("sort") || "id";
  if (!sort.value) sort.value = "id";
  filter();
  filters.classList.add("ready");

  filters.addEventListener("submit", (event) => event.preventDefault());
  filters.addEventListener("input", filter);
  filters.addEventListener("reset", () => {
    setTimeout(() => {
      filter();
      q.focus();
    }, 0);
  });
  gallery.addEventListener("click", (event) => {
    // Modified clicks and the no-script page follow the exact card link.
    const item = event.target.closest("li");
    if (!item || !event.target.closest("a") || event.ctrlKey || event.metaKey ||
        event.shiftKey || event.altKey) return;
    event.preventDefault();
    view(results.findIndex((entry) => entry.item === item));
  });
  retryArt.addEventListener("click", () => showArt(false));
  document.querySelector("#close").addEventListener("click", () => dialog.close());
  document.querySelector("#back").addEventListener("click", () => view(selected - 1));
  document.querySelector("#forward").addEventListener("click", () => view(selected + 1));
  dialog.addEventListener("keydown", (event) => {
    if (results.length < 2 || event.altKey || event.ctrlKey || event.metaKey) return;
    if (event.key === "ArrowLeft") view(selected - 1);
    if (event.key === "ArrowRight") view(selected + 1);
  });
  dialog.addEventListener("close", () => {
    if (dialog.open) return;
    portrait.replaceChildren();
    results[selected]?.link.focus();
  });
}
