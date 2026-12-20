import { artworkUrl } from "./search.js";
import { renderManaCost, renderText } from "./format.js";

const elements = Object.fromEntries([
  "catalog-version", "search-form", "card-search", "search-results", "include-other",
  "status", "retry", "card-details", "printing", "card-name", "card-fields",
  "rules-text", "flavor-section", "flavor-text", "related", "related-links",
  "artwork", "card-art", "art-status", "art-link", "no-art", "share-link", "raw-data",
].map((id) => [id, document.getElementById(id)]));

let manifest;
let worker;
let catalogGeneration = 0;
let requestId = 0;
let searchGeneration = 0;
let selectionGeneration = 0;
let hashGeneration = 0;
let selectionController;
let results = [];
let activeResult = -1;
let currentGroup;
let catalogReady;
const pending = new Map();
const shardCache = new Map();

/** Set the one live status without leaving a previous retry button visible. */
function status(message, failed = false) {
  elements.status.textContent = message;
  elements.retry.hidden = !failed;
}

/** Resolve generated paths against the project root rather than the domain root. */
function dataUrl(path) {
  const url = new URL(path, document.baseURI);
  if (url.origin !== location.origin) throw new Error("Catalog data must be served with this page.");
  return url;
}

/** Send a request to the current index worker and track its matching response. */
function askWorker(type, values = {}) {
  return new Promise((resolve, reject) => {
    // Each response is matched to its caller; keystrokes can finish out of order.
    const id = ++requestId;
    pending.set(id, { resolve, reject });
    worker.postMessage({ type, requestId: id, ...values });
  });
}

/** Load one consistent manifest and replace the worker and cached detail shards. */
async function loadCatalog(fresh = false) {
  const generation = ++catalogGeneration;
  searchGeneration += 1;
  worker?.terminate();
  for (const request of pending.values()) request.reject(new Error("Catalog reloaded."));
  pending.clear();
  shardCache.clear();
  hideResults();
  elements["card-search"].disabled = true;
  elements["include-other"].disabled = true;
  status("Loading the name index…");
  const url = dataUrl("./data/current.json");
  if (fresh) url.searchParams.set("reload", Date.now().toString());
  const response = await fetch(url, { cache: "no-cache" });
  if (!response.ok) throw new Error(`Catalog request failed (${response.status}).`);
  const next = await response.json();
  if (![1, 2].includes(next.schema_version) || typeof next.index !== "string" ||
      typeof next.shards !== "string" || typeof next.application_version !== "string") {
    throw new Error("This catalog format is not supported by this page.");
  }
  if (generation !== catalogGeneration) return;
  manifest = next;
  worker = new Worker(new URL("./search-worker.js", import.meta.url), { type: "module" });
  try {
    await new Promise((resolve, reject) => {
      // The worker owns the name index, leaving the page free to handle input.
      worker.addEventListener("error", () => {
        const error = new Error("The search worker could not load.");
        for (const request of pending.values()) request.reject(error);
        pending.clear();
        elements["card-search"].disabled = true;
        elements["include-other"].disabled = true;
        status(error.message, true);
        reject(error);
      });
      worker.addEventListener("message", ({ data }) => {
        if (generation !== catalogGeneration) return;
        if (data.type === "ready") {
          resolve();
        } else if (data.requestId !== undefined) {
          const request = pending.get(data.requestId);
          pending.delete(data.requestId);
          if (data.type === "error") request?.reject(new Error(data.error));
          else request?.resolve(data.value);
        } else if (data.type === "error") {
          reject(Object.assign(new Error(data.error), { missingIndex: data.missingIndex }));
        }
      });
      worker.postMessage({ type: "load", url: dataUrl(manifest.index).href });
    });
  } catch (error) {
    // Cached manifests can refer to an index removed by a newer Pages deployment.
    if (error.missingIndex && !fresh) return loadCatalog(true);
    throw error;
  }
  if (generation !== catalogGeneration) return;
  elements["catalog-version"].textContent =
    `MTGO ${manifest.application_version} · ${Number(manifest.object_count).toLocaleString()} objects`;
  elements["card-search"].disabled = false;
  elements["include-other"].disabled = false;
  status("Type a card name to search.");
}

/** Close the popup and its active-descendant relationship together. */
function hideResults() {
  results = [];
  activeResult = -1;
  elements["search-results"].replaceChildren();
  elements["search-results"].hidden = true;
  elements["card-search"].setAttribute("aria-expanded", "false");
  elements["card-search"].removeAttribute("aria-activedescendant");
}

/** Update keyboard highlighting without moving focus away from the search box. */
function activateResult(index) {
  activeResult = index;
  for (const [at, item] of [...elements["search-results"].children].entries()) {
    // Keep assistive technology and the visible highlight on the same result.
    item.setAttribute("aria-selected", String(at === index));
    if (at === index) {
      elements["card-search"].setAttribute("aria-activedescendant", item.id);
      item.scrollIntoView({ block: "nearest" });
    }
  }
}

/** Render only the newest worker result, using text nodes for every source name. */
async function search() {
  const generation = ++searchGeneration;
  const query = elements["card-search"].value;
  if (!query.trim()) {
    hideResults();
    status("Type a card name to search.");
    return;
  }
  try {
    const found = await askWorker("search", {
      query, includeOther: elements["include-other"].checked,
    });
    if (generation !== searchGeneration) return;
    hideResults();
    results = found;
    for (const [index, entry] of results.entries()) {
      // Pointer selection preserves textbox focus and follows the same path as Enter.
      const item = document.createElement("li");
      item.id = `result-${index}`;
      item.setAttribute("role", "option");
      item.setAttribute("aria-selected", "false");
      item.textContent = entry.name;
      item.addEventListener("pointerdown", (event) => {
        event.preventDefault();
        void selectEntry(entry);
      });
      elements["search-results"].append(item);
    }
    elements["search-results"].hidden = results.length === 0;
    elements["card-search"].setAttribute("aria-expanded", String(results.length > 0));
    status(results.length ? `${results.length} matching names. Use arrow keys and Enter to choose.` : "No matching names.");
  } catch (error) {
    if (generation === searchGeneration) status(error.message, true);
  }
}

/** Fetch only the requested detail shard and retain at most four recent shards. */
async function loadShard(shard, signal) {
  const filename = `${shard.toString(16).padStart(2, "0")}.json`;
  const url = dataUrl(`${manifest.shards}${filename}`).href;
  if (shardCache.has(url)) return shardCache.get(url);
  const response = await fetch(url, { signal });
  if (!response.ok) {
    const error = new Error(`Card details request failed (${response.status}).`);
    error.missingShard = response.status === 404;
    throw error;
  }
  const data = await response.json();
  if (!data.objects || !data.relations) throw new Error("The card detail file is invalid.");
  shardCache.set(url, data);
  if (shardCache.size > 4) shardCache.delete(shardCache.keys().next().value);
  return data;
}

/** Select an exact-name group, retrying stale bundle paths only once. */
async function selectEntry(entry, selectedId = null, retry = true) {
  const generation = ++selectionGeneration;
  searchGeneration += 1;
  selectionController?.abort();
  selectionController = new AbortController();
  hideResults();
  elements["card-search"].value = entry.name;
  status(`Loading ${entry.name}…`);
  try {
    const shard = await loadShard(entry.shard, selectionController.signal);
    if (generation !== selectionGeneration) return;
    const records = Object.hasOwn(shard.objects, entry.name) ? shard.objects[entry.name] : null;
    if (!Array.isArray(records) || !records.length) throw new Error("This name is missing from the detail file.");
    currentGroup = { entry, records, relations: shard.relations };
    if (selectedId !== null) {
      const record = records.find((item) => String(item.id) === String(selectedId));
      if (!record) throw new Error("This printing is not present in the current catalog.");
      if (!isCard(record)) elements["include-other"].checked = true;
    }
    showPrintings(selectedId);
  } catch (error) {
    if (generation !== selectionGeneration || error.name === "AbortError") return;
    if (error.missingShard && retry) {
      // An older tab can hold a manifest whose bundle a new deployment removed.
      try {
        catalogReady = loadCatalog(true);
        await catalogReady;
        if (generation !== selectionGeneration) return;
        const fresh = await askWorker("resolve", { name: entry.name });
        if (generation !== selectionGeneration) return;
        if (!fresh) throw new Error("This name is no longer in the current catalog.");
        return await selectEntry(fresh, selectedId, false);
      } catch (refreshError) {
        if (generation === selectionGeneration) status(refreshError.message, true);
        return;
      }
    }
    currentGroup = undefined;
    elements["card-details"].hidden = true;
    status(error.message, true);
  }
}

/** Schema 3 stores the object type in the MTGO map. */
function objectType(record) {
  return record.object_type ?? record.mtgo?.DIGITAL_OBJECT_TYPE_CODE_STRING;
}

/** Classify records by the explicit MTGO object type, including card components. */
function isCard(record) {
  return ["CARD", "SUBC"].includes(objectType(record));
}

/** Populate native printing controls while preserving distinct digital objects. */
function showPrintings(selectedId = null) {
  const visible = currentGroup.records.filter((record) => elements["include-other"].checked || isCard(record));
  if (!visible.length) {
    elements["card-details"].hidden = true;
    status("Enable tokens and other objects to view this name.");
    return;
  }
  const selected = visible.find((record) => String(record.id) === String(selectedId)) ||
    visible.find((record) => !record.foil && record.art_url) || visible.find((record) => !record.foil) || visible[0];
  elements.printing.replaceChildren();
  for (const record of visible) {
    // Printing labels stay useful even when a set or collector number is absent.
    const option = document.createElement("option");
    option.value = String(record.id);
    option.textContent = [record.set, record.collector_number, record.foil ? "Foil" : "Nonfoil", `ID ${record.id}`]
      .filter((value) => value !== undefined && value !== "").join(" · ");
    elements.printing.append(option);
  }
  elements.printing.value = String(selected.id);
  renderCard(selected);
  status(`${visible.length.toLocaleString()} printing${visible.length === 1 ? "" : "s"}.`);
}

/** Render a source value as text, distinguishing zero and empty color lists. */
function displayValue(value) {
  if (Array.isArray(value)) return value.length ? value.join(", ") : "Colorless";
  return value === undefined || value === null || value === "" ? "—" : String(value);
}

/** Read schema 3 integer text without coercing empty strings, groups or unknown values. */
function legacyInteger(value) {
  if (typeof value !== "string" || !/^[+-]?\d+$/.test(value.trim())) return undefined;
  const number = Number(value);
  return number >= -2147483648 && number <= 2147483647 ? number : undefined;
}

/** Schema 3 avatar effect text follows the Rust reader's unsigned 32-bit syntax. */
function legacyEffect(value) {
  if (typeof value !== "string" || !/^\+?\d+$/.test(value)) return undefined;
  const number = Number(value);
  return number <= 0xffffffff ? number : undefined;
}

/** Show a client enum name when known, or just the ID for older and unknown values. */
function enumLabel(value, legacy) {
  return value?.name ? `${value.name} (${value.id})` : value?.id ?? legacyInteger(legacy);
}

/** Both presence flags and positive MTGO integers enable a property. */
function flagValue(value) {
  if (typeof value === "boolean") return value;
  const number = legacyInteger(value);
  if (number !== undefined) return number >= 1;
}

/** Schema 3 flags only identify a side when both are valid and exactly one is enabled. */
function legacyFace(mtgo) {
  const front = mtgo.IS_FRONT_FACE === undefined ? false : flagValue(mtgo.IS_FRONT_FACE);
  const back = mtgo.IS_BACK_FACE === undefined ? false : flagValue(mtgo.IS_BACK_FACE);
  if (front === undefined || back === undefined || front === back) return undefined;
  return front ? "front" : "back";
}

/** Leave absent or unfamiliar flags out of the detail view. */
function flagLabel(value) {
  const enabled = flagValue(value);
  if (enabled !== undefined) return enabled ? "Yes" : "No";
}

/** Use the same signed values as the Vanguard gallery, including explicit zero. */
function modifierLabel(value) {
  return value > 0 ? `+${value}` : value;
}

/** Keep the printed range on each stage, including an open upper bound. */
function levelStats(levelUp) {
  return levelUp?.levels?.map((level) =>
    `${level.range ?? "Base"}: ${level.power}/${level.toughness}`).join(" · ");
}

/** Display the characteristics of one nested face without inventing a catalog link. */
function appendFace(label, face) {
  if (!face) return;
  const term = document.createElement("dt");
  const description = document.createElement("dd");
  term.textContent = label;
  const name = face.name ?? face.CARDNAME_STRING;
  const cost = face.mana_cost ?? face.MANA_COST_STRING;
  const rules = face.rules_text ?? face.REAL_ORACLETEXT_STRING;
  if (typeof name === "string") description.append(name);
  if (typeof cost === "string" && cost) {
    const mana = document.createElement("span");
    renderManaCost(mana, cost);
    description.append(" ", mana);
  }
  const types = [...(face.supertypes ?? []), ...(face.types ?? [])];
  if (types.length) {
    const typeLine = document.createElement("div");
    typeLine.textContent = types.join(" ");
    if (face.subtypes?.length) typeLine.append(" — ", face.subtypes.join(" "));
    description.append(typeLine);
  }
  const stats = face.power_toughness ?? face.POWERTOUGHNESS_STRING;
  if (typeof stats === "string" && stats) description.append(" ", stats);
  if (typeof rules === "string" && rules) {
    const text = document.createElement("div");
    text.className = "source-text";
    renderText(text, rules);
    description.append(text);
  }
  if (description.childNodes.length) elements["card-fields"].append(term, description);
}

/** Render the selected object without interpreting any source property as HTML. */
function renderCard(record) {
  const mtgo = record.mtgo || {};
  const types = record.types ?? (flagValue(mtgo.IS_VANGUARD) ? ["Vanguard"] : undefined);
  const fields = [
    ["MTGO ID", record.id], ["Set", record.set], ["Collector number", record.collector_number],
    ["Foil", record.foil ? "Yes" : "No"], ["Mana cost", record.mana_cost],
    ["Mana value", record.mana_value], ["Colors", record.colors], ["Color identity", record.color_identity],
    ["Rarity", record.rarity?.replaceAll("_", " ")], ["Artist", record.artist],
    ["Object type", objectType(record)],
  ];
  const componentName = record.component?.name ?? mtgo.COMPONENT_NAME_STRING;
  const componentVersion = record.component?.version ?? mtgo.COMPONENT_VERSION_STRING;
  const face = record.layout?.face ?? legacyFace(mtgo);
  const modalHint = record.layout?.modal_hint ?? mtgo.MODAL_FACE_HINTTEXT_STRING;
  const optional = [
    ["Color indicator", record.color_indicator],
    ["Supertypes", record.supertypes?.join(" ")],
    ["Card types", types?.join(" ")],
    ["Subtypes", record.subtypes?.join(" ")],
    ["Frame style", enumLabel(record.appearance?.frame_style, mtgo.FRAMESTYLE)],
    ["Watermark", enumLabel(record.appearance?.watermark, mtgo.WATERMARK)],
    ["Security stamp", enumLabel(record.appearance?.security_stamp, mtgo.SECURITY_STAMP)],
    ["Border color", enumLabel(record.appearance?.border_color, mtgo.BORDER_COLOR)],
    ["Premium effect", enumLabel(record.appearance?.premium_effect) ?? legacyEffect(mtgo.PREMIUM_EFFECT)],
    ["Form factor", enumLabel(record.layout?.form_factor, mtgo.FORM_FACTOR)],
    ["Title icon", enumLabel(record.layout?.title_icon, mtgo.TITLE_ICON)],
    ["Text position", enumLabel(record.layout?.text_position, mtgo.TEXT_POSITION)],
    ["Face", face === "front" ? "Front" : face === "back" ? "Back" : undefined],
    ["Modal hint", typeof modalHint === "string" && modalHint ? modalHint : undefined],
    ["Power / toughness", record.power_toughness ?? mtgo.POWERTOUGHNESS_STRING],
    ["Level up cost", record.level_up?.cost ?? mtgo.LEVEL_UP_COST_STRING],
    ["Level stats", levelStats(record.level_up)],
    ["Loyalty", record.loyalty ?? mtgo.LOYALTY_STRING ?? mtgo.LOYALTY],
    ["Defense", record.defense ?? mtgo.DEFENSE_STRING],
    ["Printed set", record.printed_set ?? mtgo.PRINTEDCARDSET_STRING],
    ["Component", componentName],
    ["Component version", typeof componentName === "string" ? componentVersion : undefined],
    ["Alternate name", record.alternate_name ?? mtgo.ALT_NAME_STRING],
    ["Interchangeable name", record.interchangeable_name ?? mtgo.INTERCHANGEABLE_NAME_STRING],
    ["Promo", flagLabel(record.promo ?? mtgo.IS_PROMO)],
    ["Promo label", (record.promo_label ?? mtgo.PROMO_LABEL_STRING) || undefined],
    ["Untradable", flagLabel(record.untradable ?? mtgo.UNTRADABLE)],
    ["Starting hand size change", modifierLabel(record.hand_modifier ?? legacyInteger(mtgo.STARTING_HAND_SIZE_CHANGE))],
    ["Starting life total change", modifierLabel(record.life_modifier ?? legacyInteger(mtgo.STARTING_LIFE_TOTAL_CHANGE))],
  ];
  fields.push(...optional.filter(([, value]) => typeof value === "string" || typeof value === "number" || Array.isArray(value)));
  elements["card-fields"].replaceChildren();
  for (const [label, value] of fields) {
    // Explicit elements keep nested or unusual source values out of HTML parsing.
    const term = document.createElement("dt");
    const description = document.createElement("dd");
    term.textContent = label;
    if (label === "Mana cost" || label === "Level up cost") renderManaCost(description, value);
    else if (label === "Modal hint") {
      description.classList.add("source-text");
      renderText(description, value);
    } else description.textContent = displayValue(value);
    elements["card-fields"].append(term, description);
  }
  if (record.room || flagValue(mtgo.IS_ROOM)) {
    appendFace("Left door", record.room?.left ?? mtgo.LEFT_HALF_ATTRIBUTES_LIST);
    appendFace("Right door", record.room?.right ?? mtgo.RIGHT_HALF_ATTRIBUTES_LIST);
  }
  if (record.prototype || flagValue(mtgo.PROTOTYPE)) {
    appendFace("Prototype", record.prototype ?? mtgo.PROTOTYPE_ATTRIBUTES_LIST);
  }
  if (record.flipped || flagValue(mtgo.FLIP_CARD)) {
    appendFace("Flipped", record.flipped ?? mtgo.FLIPPED_ATTRIBUTES_LIST);
  }
  elements["card-name"].textContent = record.name;
  renderText(elements["rules-text"], record.rules_text || "No rules text.");
  elements["flavor-section"].hidden = !record.flavor_text;
  renderText(elements["flavor-text"], record.flavor_text);
  elements["raw-data"].textContent = JSON.stringify(record, null, 2);
  const hash = `#${new URLSearchParams({ name: record.name, id: String(record.id) })}`;
  history.replaceState(null, "", hash);
  elements["share-link"].href = hash;
  renderArtwork(record);
  renderRelations(record);
  elements["card-details"].hidden = false;
}

/** Display a normal cross-origin image and a separate direct artwork link. */
function renderArtwork(record) {
  const url = artworkUrl(record.art_url);
  elements.artwork.hidden = !url;
  elements["no-art"].hidden = Boolean(url);
  const image = elements["card-art"];
  image.removeAttribute("src");
  image.hidden = false;
  if (!url) return;
  elements["art-link"].href = url;
  elements["art-status"].textContent = "Artwork";
  image.alt = `${record.name} artwork`;
  image.onerror = () => {
    // Keep the direct URL available even when the CDN image cannot be loaded.
    if (image.src !== url) return;
    image.hidden = true;
    elements["art-status"].textContent = "Artwork could not be loaded";
  };
  image.src = url;
}

/** Link validated relations using their resolved exact names and catalog IDs. */
function renderRelations(record) {
  const relations = currentGroup.relations[String(record.id)] || {};
  // Same-name clone bases already have a record here, including in schema 3.
  const base = record.relationships?.clone_of ?? record.mtgo?.CLONE_ID;
  const baseId = typeof base === "string" && /^(?:DOC_)?\+?\d+$/.test(base) ? Number(base.replace(/^DOC_/, "")) : base;
  const cloneOf = relations.clone_of ?? (Number.isSafeInteger(baseId)
    ? currentGroup.records.find((item) => item.id === baseId) : undefined);
  const entries = [
    ["Clone of", cloneOf],
    ["Other face", relations.other_face], ["Parent card", relations.parent],
    ["Other half", relations.other_half],
    ["Hidden subcard", relations.hidden_child], ["Parent of hidden subcard", relations.hidden_parent],
    ...(relations.split_faces || []).map((target) => ["Half", target]),
    // Every meld record names all three sides, including its own ordinary printing.
    ["Meld result", relations.meld_result],
    ["Meld component A", relations.meld_a], ["Meld component B", relations.meld_b],
  ].filter(([, target]) => target && target.id !== record.id);
  elements["related-links"].replaceChildren();
  for (const [label, target] of entries) {
    // Fragments also work as standalone shared links on a project Pages site.
    const link = document.createElement("a");
    link.href = `#${new URLSearchParams({ name: target.name, id: String(target.id) })}`;
    link.textContent = `${label}: ${target.name} (ID ${target.id})`;
    elements["related-links"].append(link);
  }
  elements.related.hidden = entries.length === 0;
}

/** Resolve a shared name through the index before fetching its details. */
async function navigateHash() {
  const generation = ++hashGeneration;
  try {
    await catalogReady;
    if (generation !== hashGeneration) return;
    const parameters = new URLSearchParams(location.hash.slice(1));
    const name = parameters.get("name");
    if (!name) return;
    const entry = await askWorker("resolve", { name });
    if (generation !== hashGeneration) return;
    if (!entry) throw new Error("This name is not present in the current catalog.");
    await selectEntry(entry, parameters.get("id"));
  } catch (error) {
    if (generation === hashGeneration) status(error.message, true);
  }
}

elements["card-search"].addEventListener("input", () => void search());
elements["card-search"].addEventListener("keydown", (event) => {
  // Arrow navigation leaves focus in the combobox until a result is selected.
  if (event.key === "Escape") hideResults();
  if (!results.length) return;
  if (event.key === "ArrowDown" || event.key === "ArrowUp") {
    event.preventDefault();
    const change = event.key === "ArrowDown" ? 1 : -1;
    activateResult(activeResult < 0 && change < 0 ? results.length - 1 :
      (activeResult + change + results.length) % results.length);
  }
});
elements["search-form"].addEventListener("submit", (event) => {
  event.preventDefault();
  if (results.length) void selectEntry(results[Math.max(activeResult, 0)]);
});
elements["include-other"].addEventListener("change", () => {
  if (currentGroup) showPrintings(elements.printing.value);
  void search();
});
elements.printing.addEventListener("change", () => {
  const record = currentGroup?.records.find((item) => String(item.id) === elements.printing.value);
  if (record) renderCard(record);
});
document.addEventListener("pointerdown", (event) => {
  if (!elements["search-form"].contains(event.target)) hideResults();
});
elements.retry.addEventListener("click", () => {
  // Cancel details from the old bundle before installing a fresh manifest.
  selectionGeneration += 1;
  selectionController?.abort();
  currentGroup = undefined;
  elements["card-details"].hidden = true;
  catalogReady = loadCatalog(true);
  void navigateHash();
});
window.addEventListener("hashchange", () => void navigateHash());
catalogReady = loadCatalog();
void navigateHash();
