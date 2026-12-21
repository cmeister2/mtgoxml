import { readFileSync } from "node:fs";
import { expect, test } from "@playwright/test";
import { Environment } from "minijinja-js";

const artworkHost = "mtgo.patch.daybreakgames.com";
const localOrigin = "http://127.0.0.1:4174";
const manaStylesheet = "https://cdn.jsdelivr.net/npm/mana-font@1.18.0/css/mana.min.css";
const previewImage = '<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16"><rect width="16" height="16" fill="green"/></svg>';
const artworkUrl = `http://${artworkHost}/example.jpg`;

function card(id, name, fields = {}) {
  // Supply only properties needed by the UI cases, rather than a release snapshot.
  return { id, name, set: "TEST", foil: false,
    mtgo: { DIGITAL_OBJECT_TYPE_CODE_STRING: "CARD" }, ...fields };
}

const meld = {
  meld_result: { id: 61096, name: "Brisela, Voice of Nightmares", shard: 4 },
  meld_a: { id: 61100, name: "Gisela, the Broken Blade", shard: 4 },
  meld_b: { id: 61098, name: "Bruna, the Fading Light", shard: 4 },
};

const shards = {
  "00": { objects: { "Mystical Tutor": [
    card(101, "Mystical Tutor", { art_url: artworkUrl,
      rules_text: "Search your library for an instant or sorcery card.",
      flavor_text: "@iA student searches for @imeaning@i.@i" }),
    card(102, "Mystical Tutor", { foil: true, art_url: artworkUrl,
      flavor_text: "@iAn unfinished thought",
      mtgo: { DIGITAL_OBJECT_TYPE_CODE_STRING: "CARD", CLONE_ID: "101" } }),
    card(103, "Mystical Tutor", { foil: true, object_type: "CARD", relationships: { clone_of: 101 }, mtgo: {} }),
  ] }, relations: {} },
  "01": { objects: {
    "Delver of Secrets": [card(201, "Delver of Secrets", {
      mtgo: { DIGITAL_OBJECT_TYPE_CODE_STRING: "CARD", IS_FRONT_FACE: true, IS_BACK_FACE: "0" },
      rules_text: "Choose one @-\\n** Add {U}.\\n** Pay {#wb-} or {#bp-#bp-}. @i({p} is snow mana.)@i\\n{P} {PP} {Q} {TK} {a}",
    })],
    "Insectile Aberration": [card(202, "Insectile Aberration", { color_indicator: ["U"], layout: { face: "back" } })],
  }, relations: {
    "201": { other_face: { id: 202, name: "Insectile Aberration", shard: 1 } },
    "202": { other_face: { id: 201, name: "Delver of Secrets", shard: 1 } },
  } },
  "02": { objects: {
    "Ardenvale Tactician": [card(78096, "Ardenvale Tactician")],
    "Dizzying Swoop": [card(78098, "Dizzying Swoop", { object_type: "SUBC" })],
    "Fire // Ice": [card(401, "Fire // Ice")],
    Fire: [card(402, "Fire", { mana_cost: "2#wb-#bp-p",
      mtgo: { DIGITAL_OBJECT_TYPE_CODE_STRING: "SUBC" } })],
    Ice: [card(403, "Ice", { mtgo: { DIGITAL_OBJECT_TYPE_CODE_STRING: "SUBC" } })],
  }, relations: {
    "78096": { hidden_child: { id: 78098, name: "Dizzying Swoop", shard: 2 } },
    "78098": { hidden_parent: { id: 78096, name: "Ardenvale Tactician", shard: 2 } },
    "401": { split_faces: [
      { id: 402, name: "Fire", shard: 2 }, { id: 403, name: "Ice", shard: 2 },
    ] },
    "402": { parent: { id: 401, name: "Fire // Ice", shard: 2 } },
  } },
  "03": { objects: {
    "Éowyn, Shieldmaiden": [card(501, "Éowyn, Shieldmaiden", {
      mtgo: { DIGITAL_OBJECT_TYPE_CODE_STRING: "CARD", PRINTED_STATS: { POWER: "*", TOUGHNESS: "X" } },
    })],
    Treasure: [card(601, "Treasure", { mtgo: { DIGITAL_OBJECT_TYPE_CODE_STRING: "TOKN" } })],
    "Guul Draz Assassin": [card(36344, "Guul Draz Assassin", {
      level_up: { cost: "1B", levels: [
        { power: 1, toughness: 1, rules_text: "Level up {1B}" },
        { counters_needed: 2, range: "2-3", power: 2, toughness: 2, rules_text: "" },
        { counters_needed: 4, range: "4+", power: 4, toughness: 4, rules_text: "" },
      ] },
    })],
    "Grand Entryway // Elegant Rotunda": [card(129941, "Grand Entryway // Elegant Rotunda", {
      room: {
        left: { name: "Grand Entryway", mana_cost: "1W", rules_text: "Create a 1/1 Glimmer.", mtgo: {} },
        right: { name: "Elegant Rotunda", mana_cost: "2W", rules_text: "Put a +1/+1 counter.", mtgo: {} },
      },
    })],
    "Woodcaller Automaton": [card(104554, "Woodcaller Automaton", {
      power_toughness: "8/8",
      prototype: { mana_cost: "2GG", mana_value: 4, colors: ["G"], power_toughness: "3/3", mtgo: {} },
    })],
    "Bushi Tenderfoot": [card(21205, "Bushi Tenderfoot", {
      flipped: { name: "Kenzo the Hardhearted", supertypes: ["Legendary"], types: ["Creature"],
        subtypes: ["Human", "Samurai"], rules_text: "Double strike", mtgo: {} },
    })],
    "Testing Bundle": [card(701, "Testing Bundle", {
      mtgo: { DIGITAL_OBJECT_TYPE_CODE_STRING: "BSTR" },
      rules_text: "A [b]Toolkit [i]contents[/i][/b] description. [u]Unknown[/u] [/b] <Token.Name=Faction>.",
    })],
    "Literal <img> example": [card(801, "Literal <img> example", {
      rules_text: '<img src=x onerror="window.sourceWasExecuted=true">\\n@iFixture text@i\\n[script]Unknown[/script] {NO_SUCH_SYMBOL}',
      flavor_text: 'Plain @i<img src=x onerror="window.flavorWasExecuted=true">@i\\n@-Attribution',
    })],
    "Avatar - Éowyn & Co.": [card(901, "Avatar - Éowyn & Co.", {
      set: "CC", object_type: "CARD", types: ["Vanguard"], untradable: true,
      hand_modifier: 1, life_modifier: -2, appearance: { frame_style: { id: 11, name: "VanguardAvatar" } }, mtgo: {},
    })],
    "Nissa, Steward of Elements": [card(64010, "Nissa, Steward of Elements", {
      mtgo: { DIGITAL_OBJECT_TYPE_CODE_STRING: "CARD", FRAMESTYLE: "34", LOYALTY_STRING: "X", WATERMARK: "0", TITLE_ICON: "3",
        BORDER_COLOR: "2", PREMIUM_EFFECT: "1" },
    })],
    "Life from the Loam": [card(23377, "Life from the Loam", {
      appearance: {
        watermark: { id: 14, name: "GuildGolgari" },
        premium_effect: { id: 1, name: "TraditionalFoil" },
      },
    })],
    "Nethroi, Apex of Death": [card(80905, "Nethroi, Apex of Death", {
      supertypes: ["Legendary"], types: ["Creature"], subtypes: ["Cat", "Nightmare", "Beast"],
      object_type: "CARD", power_toughness: "5/5", alternate_name: "Biollante, Plant Beast Form",
      component: { name: "IKO Promo Cards" }, promo_label: "",
      appearance: {
        security_stamp: { id: 1, name: "OvalFoil" },
        frame_style: { id: 77, name: "IKOShowcaseToho" },
      },
      layout: { text_position: { id: 3, name: "High" } },
      set: "PRM", printed_set: "IKO", promo: true, mtgo: {},
    })],
    "Invasion of Ravnica": [card(109794, "Invasion of Ravnica", {
      component: { name: "Cards Main Set", version: "001" }, promo_label: "Story Spotlight",
      layout: { form_factor: { id: 1, name: "Transform" }, title_icon: { id: 11, name: "TDFCFront" }, face: "front" },
      object_type: "CARD", defense: "4", appearance: { frame_style: { id: 137 } }, mtgo: {},
    })],
    "Emeria's Call": [card(82959, "Emeria's Call", {
      layout: { face: "front", modal_hint: "Land\\n{T}: Add {W}." },
    })],
    "Emeria, Shattered Skyclave": [card(82961, "Emeria, Shattered Skyclave", {
      mtgo: { DIGITAL_OBJECT_TYPE_CODE_STRING: "CARD", IS_BACK_FACE: true,
        MODAL_FACE_HINTTEXT_STRING: "Sorcery\\n{4}{W}{W}{W}" },
    })],
    "Avatar - Congress": [card(32035, "Avatar - Congress", {
      set: "CC", mtgo: { DIGITAL_OBJECT_TYPE_CODE_STRING: "CARD", IS_VANGUARD: "1",
        STARTING_HAND_SIZE_CHANGE: "0", STARTING_LIFE_TOTAL_CHANGE: "0" },
    })],
  }, relations: {} },
  "04": { objects: {
    [meld.meld_result.name]: [
      card(61096, meld.meld_result.name), card(61097, meld.meld_result.name, { foil: true }),
    ],
    [meld.meld_a.name]: [card(61100, meld.meld_a.name)],
    [meld.meld_b.name]: [card(61098, meld.meld_b.name)],
  }, relations: { "61096": meld, "61097": meld, "61098": meld, "61100": meld } },
};
// Explicit shard addresses and relationships test the browser contract; Rust tests
// cover generating those addresses and resolving the original MTGO references.
const index = [
  ["Mystical Tutor", 0, 1], ["Delver of Secrets", 1, 1], ["Insectile Aberration", 1, 1],
  ["Ardenvale Tactician", 2, 1], ["Dizzying Swoop", 2, 2],
  ["Fire // Ice", 2, 1], ["Fire", 2, 2], ["Ice", 2, 2],
  ["Éowyn, Shieldmaiden", 3, 1], ["Treasure", 3, 4], ["Testing Bundle", 3, 8],
  ["Literal <img> example", 3, 1], ["Avatar - Éowyn & Co.", 3, 1],
  ["Nissa, Steward of Elements", 3, 1], ["Nethroi, Apex of Death", 3, 1], ["Invasion of Ravnica", 3, 1],
  ["Avatar - Congress", 3, 1], ["Life from the Loam", 3, 1],
  ["Emeria's Call", 3, 1], ["Emeria, Shattered Skyclave", 3, 1],
  ["Guul Draz Assassin", 3, 1],
  ["Grand Entryway // Elegant Rotunda", 3, 1],
  ["Woodcaller Automaton", 3, 1],
  ["Bushi Tenderfoot", 3, 1],
  ...Object.values(meld).map(({ name, shard }) => [name, shard, 1]),
];
const manifest = {
  schema_version: 1, application_version: "1.2.3.4",
  object_count: Object.values(shards).flatMap((shard) => Object.values(shard.objects).flat()).length,
  index: "data/mock/index.json", shards: "data/mock/",
};
const data = new Map([
  ["/mtgoxml/data/current.json", manifest], ["/mtgoxml/data/mock/index.json", index],
  ...Object.entries(shards).map(([id, shard]) => [`/mtgoxml/data/mock/${id}.json`, shard]),
]);

function dataResponse(url) {
  // Unknown bundle paths reproduce deployment removal without generated files.
  return data.has(url.pathname) ? { json: data.get(url.pathname) } :
    { status: 404, body: "No such browser data." };
}

test.beforeEach(async ({ context }) => {
  // Serve frontend files normally; all catalog and CDN responses stay in memory.
  await context.route("**/*", async (route) => {
    const url = new URL(route.request().url());
    if (url.origin === localOrigin) {
      if (url.pathname.startsWith("/mtgoxml/data/")) await route.fulfill(dataResponse(url));
      else await route.continue();
    } else if (url.href === manaStylesheet) {
      await route.fulfill({ contentType: "text/css", body: ".ms { display: inline-block; width: 1em; height: 1em; }" });
    } else if (url.hostname === artworkHost) {
      await route.fulfill({ contentType: "image/svg+xml", body: previewImage });
    } else {
      await route.abort("blockedbyclient");
    }
  });
});

async function openCatalog(page, fragment = "") {
  // A ready search control means both the manifest and worker-owned index loaded.
  await page.goto("./" + fragment);
  await expect(page.locator("#card-search")).toBeEnabled();
}

async function chooseName(page, query, name = query) {
  // Match the exact displayed name so the tests also catch duplicate-name results.
  await page.locator("#card-search").fill(query);
  await page.getByRole("option", { name, exact: true }).click();
  await expect(page.locator("#card-name")).toHaveText(name);
}

async function rawObject(page) {
  return JSON.parse(await page.locator("#raw-data").textContent());
}

test("loads only the index initially and one detail shard on selection", async ({ page, context }) => {
  const paths = [];
  context.on("request", (request) => paths.push(new URL(request.url()).pathname));
  await openCatalog(page);
  await expect(page.locator("#catalog-version")).toContainText(manifest.application_version);
  expect(paths.filter((pathname) => /\/data\/.+\/[0-9a-f]{2}\.json$/.test(pathname))).toEqual([]);
  expect(paths.some((pathname) => pathname.endsWith("/index.json"))).toBe(true);

  await chooseName(page, "Mystical Tutor");
  expect(paths.filter((pathname) => /\/data\/.+\/[0-9a-f]{2}\.json$/.test(pathname))).toHaveLength(1);
  expect(paths.some((pathname) => /card-data|\.xml|\.manifest/.test(pathname))).toBe(false);
  await expect(page.locator("#art-link")).toHaveAttribute("href", /^https:\/\/mtgo\.patch\.daybreakgames\.com\//);
  expect(await page.locator("#card-art").getAttribute("crossorigin")).toBeNull();
  await expect.poll(() => page.locator("#card-art").evaluate((image) => image.naturalWidth)).toBe(16);
});

test("keyboard autocomplete and foil selection preserve the exact object", async ({ page }) => {
  await openCatalog(page);
  await page.locator("#card-search").fill("Mystical");
  await expect(page.getByRole("option", { name: "Mystical Tutor", exact: true })).toBeVisible();
  await page.locator("#card-search").press("ArrowDown");
  await page.locator("#card-search").press("Enter");
  await expect(page.locator("#card-name")).toHaveText("Mystical Tutor");
  await page.locator("#printing").selectOption("102");
  await expect.poll(async () => (await rawObject(page)).id).toBe(102);
  expect((await rawObject(page)).foil).toBe(true);
  expect((await rawObject(page)).mtgo.CLONE_ID).toBe("101");
  await expect(page).toHaveURL(/id=102/);
  await page.getByRole("link", { name: "Clone of: Mystical Tutor (ID 101)" }).click();
  await expect(page.locator("#printing")).toHaveValue("101");
  await expect(page.locator("#related-links a")).toHaveCount(0);
});

test("a same-name clone links to its base without a raw CLONE_ID", async ({ page }) => {
  await openCatalog(page, "#name=Mystical+Tutor&id=103");
  await page.getByRole("link", { name: "Clone of: Mystical Tutor (ID 101)" }).click();
  await expect(page.locator("#printing")).toHaveValue("101");
});

test("tokens and products are opt-in and remain distinct objects", async ({ page }) => {
  await openCatalog(page);
  await page.locator("#card-search").fill("Treasure");
  await expect(page.locator("#status")).toHaveText("No matching names.");
  await expect(page.getByRole("option", { name: "Treasure", exact: true })).toHaveCount(0);
  await page.locator("#include-other").check();
  await page.getByRole("option", { name: "Treasure", exact: true }).click();
  await expect(page.locator("#card-name")).toHaveText("Treasure");
  expect((await rawObject(page)).id).toBe(601);
  await expect(page.locator("#no-art")).toBeVisible();
  await chooseName(page, "Testing Bundle");
  expect((await rawObject(page)).mtgo.DIGITAL_OBJECT_TYPE_CODE_STRING).toBe("BSTR");
});

test("level up shows the cost and all three stages in order", async ({ page }) => {
  await openCatalog(page);
  await chooseName(page, "Guul Draz Assassin");
  const stats = page.locator('#card-fields dt:text-is("Level stats") + dd');
  await expect(stats).toHaveText("Base: 1/1 · 2-3: 2/2 · 4+: 4/4");
  await expect(page.locator('#card-fields dt:text-is("Level up cost") + dd').getByRole("img")).toHaveCount(2);
  await chooseName(page, "Mystical Tutor");
  await expect(stats).toHaveCount(0);
});

test("Room doors show each name, mana cost and rules together", async ({ page }) => {
  await openCatalog(page);
  await chooseName(page, "Grand Entryway // Elegant Rotunda");
  const left = page.locator('#card-fields dt:text-is("Left door") + dd');
  const right = page.locator('#card-fields dt:text-is("Right door") + dd');
  await expect(left).toContainText("Grand Entryway");
  await expect(left.getByRole("img")).toHaveCount(2);
  await expect(right).toContainText("Elegant Rotunda");
  await expect(right).toContainText("Put a +1/+1 counter.");
  await chooseName(page, "Mystical Tutor");
  await expect(left).toHaveCount(0);
  await expect(right).toHaveCount(0);
});

test("prototype stats stay separate from the full-size printing", async ({ page }) => {
  await openCatalog(page);
  await chooseName(page, "Woodcaller Automaton");
  const alternate = page.locator('#card-fields dt:text-is("Prototype") + dd');
  await expect(alternate.getByRole("img")).toHaveCount(3);
  await expect(alternate).toContainText("3/3");
  await expect(page.locator('#card-fields dt:text-is("Power / toughness") + dd')).toHaveText("8/8");
});

test("flipped cards show their own name, types and abilities", async ({ page }) => {
  await openCatalog(page);
  await chooseName(page, "Bushi Tenderfoot");
  const flipped = page.locator('#card-fields dt:text-is("Flipped") + dd');
  await expect(flipped).toContainText("Kenzo the Hardhearted");
  await expect(flipped).toContainText("Legendary Creature — Human Samurai");
  await expect(flipped).toContainText("Double strike");
  await expect(page.locator("#related-links a")).toHaveCount(0);
});

test("shows promoted fields and schema 3 statistics without rewriting source records", async ({ page }) => {
  const field = (label) => page.locator(`#card-fields dt:text-is("${label}") + dd`);
  await openCatalog(page);
  await chooseName(page, "Nissa, Steward of Elements");
  await expect(field("Loyalty")).toHaveText("X");
  await expect(field("Frame style")).toHaveText("34");
  await expect(field("Watermark")).toHaveText("0");
  await expect(field("Title icon")).toHaveText("3");
  await expect(field("Border color")).toHaveText("2");
  await expect(field("Premium effect")).toHaveText("1");
  expect((await rawObject(page)).mtgo.LOYALTY_STRING).toBe("X");

  await chooseName(page, "Life from the Loam");
  await expect(field("Watermark")).toHaveText("GuildGolgari (14)");
  await expect(field("Premium effect")).toHaveText("TraditionalFoil (1)");

  await chooseName(page, "Nethroi, Apex of Death");
  await expect(field("Watermark")).toHaveCount(0);
  await expect(field("Premium effect")).toHaveCount(0);
  await expect(field("Loyalty")).toHaveCount(0);
  await expect(field("Object type")).toHaveText("CARD");
  await expect(field("Supertypes")).toHaveText("Legendary");
  await expect(field("Card types")).toHaveText("Creature");
  await expect(field("Subtypes")).toHaveText("Cat Nightmare Beast");
  await expect(field("Power / toughness")).toHaveText("5/5");
  await expect(field("Alternate name")).toHaveText("Biollante, Plant Beast Form");
  await expect(field("Frame style")).toHaveText("IKOShowcaseToho (77)");
  await expect(field("Set")).toHaveText("PRM");
  await expect(field("Printed set")).toHaveText("IKO");
  await expect(field("Component")).toHaveText("IKO Promo Cards");
  await expect(field("Security stamp")).toHaveText("OvalFoil (1)");
  await expect(field("Border color")).toHaveCount(0);
  await expect(field("Text position")).toHaveText("High (3)");
  await expect(field("Face")).toHaveCount(0);
  await expect(field("Component version")).toHaveCount(0);
  await expect(field("Promo")).toHaveText("Yes");
  await expect(field("Promo label")).toHaveCount(0);
  expect((await rawObject(page)).mtgo).toEqual({});

  await chooseName(page, "Invasion of Ravnica");
  await expect(field("Defense")).toHaveText("4");
  await expect(field("Promo label")).toHaveText("Story Spotlight");
  await expect(field("Component")).toHaveText("Cards Main Set");
  await expect(field("Component version")).toHaveText("001");
  await expect(field("Frame style")).toHaveText("137");
  await expect(field("Form factor")).toHaveText("Transform (1)");
  await expect(field("Title icon")).toHaveText("TDFCFront (11)");
  await expect(field("Face")).toHaveText("Front");
  await expect(field("Text position")).toHaveCount(0);
  await expect(field("Modal hint")).toHaveCount(0);

  await chooseName(page, "Emeria's Call");
  await expect(field("Modal hint")).toContainText("Land");
  await expect(field("Modal hint").getByRole("img", { name: "tap" })).toBeVisible();
  await expect(field("Modal hint").getByRole("img", { name: "white mana" })).toBeVisible();
  expect((await rawObject(page)).layout.modal_hint).toBe("Land\\n{T}: Add {W}.");

  await chooseName(page, "Emeria, Shattered Skyclave");
  await expect(field("Modal hint")).toContainText("Sorcery");
  await expect(field("Modal hint").getByRole("img", { name: "white mana" })).toHaveCount(3);
  expect((await rawObject(page)).mtgo.MODAL_FACE_HINTTEXT_STRING).toBe("Sorcery\\n{4}{W}{W}{W}");

  await chooseName(page, "Avatar - Congress");
  await expect(field("Card types")).toHaveText("Vanguard");
  await expect(field("Vanguard")).toHaveCount(0);
  await expect(field("Starting hand size change")).toHaveText("0");
  await expect(field("Starting life total change")).toHaveText("0");
});

test("double-faced links select the resolved target and expose its return link", async ({ page }) => {
  await openCatalog(page);
  await chooseName(page, "Delver of Secrets");
  const face = page.locator('#card-fields dt:text-is("Face") + dd');
  await expect(face).toHaveText("Front");
  await page.locator("#related-links").getByRole("link", { name: /Insectile Aberration/ }).click();
  await expect(page.locator("#card-name")).toHaveText("Insectile Aberration");
  await expect(face).toHaveText("Back");
  await expect(page.locator('#card-fields dt:text-is("Color indicator") + dd')).toHaveText("U");
  expect((await rawObject(page)).id).toBe(202);
  await expect(page.locator("#related-links").getByRole("link", { name: /Delver of Secrets/ })).toBeVisible();
});

test("hidden subcards link to their source printing", async ({ page }) => {
  await openCatalog(page);
  await chooseName(page, "Ardenvale Tactician");
  await page.getByRole("link", { name: /Hidden subcard: Dizzying Swoop/ }).click();
  await expect(page.locator("#printing")).toHaveValue("78098");
  await page.getByRole("link", { name: /Parent of hidden subcard: Ardenvale Tactician/ }).click();
  await expect(page.locator("#printing")).toHaveValue("78096");
});

test("split cards expose both components and their parent", async ({ page }) => {
  await openCatalog(page);
  await chooseName(page, "Fire // Ice");
  await expect(page.locator("#related-links").getByRole("link", { name: /Ice/ })).toBeVisible();
  await page.locator("#related-links").getByRole("link", { name: /Fire/ }).click();
  await expect(page.locator("#card-name")).toHaveText("Fire");
  expect((await rawObject(page)).id).toBe(402);
  await expect(page.locator("#related-links").getByRole("link", { name: /Fire \/\/ Ice/ })).toBeVisible();
});

test("meld links follow each declared printing and omit the selected ID", async ({ page }) => {
  await openCatalog(page);
  await chooseName(page, "Brisela", meld.meld_result.name);
  const links = page.locator("#related-links").getByRole("link");
  await expect(links).toHaveCount(2);
  await links.filter({ hasText: /Meld component A: Gisela/ }).click();
  await expect(page.locator("#printing")).toHaveValue("61100");
  await links.filter({ hasText: /Meld component B: Bruna/ }).click();
  await expect(page.locator("#printing")).toHaveValue("61098");
  await links.filter({ hasText: /Meld result: Brisela/ }).click();
  await expect(page.locator("#printing")).toHaveValue("61096");

  await page.locator("#printing").selectOption("61097");
  await expect(links).toHaveCount(3);
  await links.filter({ hasText: /Meld result: Brisela/ }).click();
  await expect(page.locator("#printing")).toHaveValue("61096");
});

test("printing share links work under a GitHub Pages project prefix", async ({ page }) => {
  await openCatalog(page, "#name=Mystical+Tutor&id=102");
  await expect(page.locator("#card-name")).toHaveText("Mystical Tutor");
  await expect(page.locator("#printing")).toHaveValue("102");
  expect((await rawObject(page)).id).toBe(102);
  await expect(page.locator("#share-link")).toHaveAttribute("href", /name=Mystical\+Tutor&id=102/);
});

test("MTGO source markup stays text rather than executable HTML", async ({ page }) => {
  await openCatalog(page);
  await chooseName(page, "Literal", "Literal <img> example");
  await expect(page.locator("#rules-text")).toContainText('<img src=x onerror="window.sourceWasExecuted=true">');
  await expect(page.locator("#rules-text img")).toHaveCount(0);
  expect(await page.evaluate(() => window.sourceWasExecuted)).toBeUndefined();
  expect((await rawObject(page)).rules_text).toContain("@iFixture text@i");
  await expect(page.locator("#rules-text i")).toHaveText("Fixture text");
  await expect(page.locator("#rules-text")).toContainText("[script]Unknown[/script] {NO_SUCH_SYMBOL}");
  await expect(page.locator("#flavor-text i")).toHaveText('<img src=x onerror="window.flavorWasExecuted=true">');
  await expect(page.locator("#flavor-text img")).toHaveCount(0);
  await expect(page.locator("#flavor-text")).toContainText("\n—Attribution");
  expect(await page.evaluate(() => window.flavorWasExecuted)).toBeUndefined();
  expect((await rawObject(page)).flavor_text).toContain("@i<img");
});

test("flavor markers toggle italic and normal spans while raw text is retained", async ({ page }) => {
  await openCatalog(page);
  await chooseName(page, "Mystical Tutor");
  await expect(page.locator("#flavor-text")).toHaveText("A student searches for meaning.");
  await expect(page.locator("#flavor-text i")).toHaveText(["A student searches for ", "."]);
  expect(await page.locator("#flavor-text i").first().evaluate((span) => getComputedStyle(span).fontStyle)).toBe("italic");
  expect((await rawObject(page)).flavor_text).toBe("@iA student searches for @imeaning@i.@i");

  await page.locator("#printing").selectOption("102");
  await expect(page.locator("#flavor-text i")).toHaveText("An unfinished thought");
  await page.locator("#printing").selectOption("101");
  await expect(page.locator("#flavor-text")).toHaveText("A student searches for meaning.");
});

test("rules render modal bullets, dash separators, and italic reminders", async ({ page }) => {
  await openCatalog(page);
  await chooseName(page, "Delver of Secrets");
  const rules = page.locator("#rules-text");
  await expect(rules).toContainText("Choose one —\n• Add");
  await expect(rules).toContainText("• Pay");
  await expect(rules.locator("i")).toContainText("is snow mana.");
  expect(await rules.locator("i").evaluate((element) => getComputedStyle(element).fontStyle)).toBe("italic");
  expect((await rawObject(page)).rules_text).toContain("Choose one @-\\n** Add {U}.");
});

test("rules symbols keep snow, pawprints, hybrid, and Phyrexian meanings distinct", async ({ page }) => {
  await openCatalog(page);
  await expect(page.locator('link[href*="mana-font"]')).toHaveAttribute("href", manaStylesheet);
  await chooseName(page, "Delver of Secrets");
  const rules = page.locator("#rules-text");
  await expect(rules.getByRole("img", { name: "snow mana", exact: true })).toHaveClass(/\bms-s\b/);
  await expect(rules.getByRole("img", { name: "pawprint", exact: true })).toHaveCount(3);
  await expect(rules.getByRole("img", { name: "white or black mana", exact: true })).toHaveClass(/\bms-wb\b/);
  await expect(rules.getByRole("img", { name: "black Phyrexian mana", exact: true })).toHaveCount(2);
  await expect(rules.getByRole("img", { name: "untap", exact: true })).toBeVisible();
  await expect(rules.getByRole("img", { name: "ticket", exact: true })).toBeVisible();
  await expect(rules.getByRole("img", { name: "10 generic mana", exact: true })).toHaveClass(/\bms-10\b/);
  expect((await rawObject(page)).rules_text).toContain("{p}");
  expect((await rawObject(page)).rules_text).toContain("{P} {PP}");
});

test("compact MTGO mana costs render without modifying their source", async ({ page }) => {
  await openCatalog(page);
  await chooseName(page, "Fire");
  const cost = page.locator('#card-fields dt:text-is("Mana cost") + dd');
  await expect(cost.getByRole("img")).toHaveCount(4);
  await expect(cost.getByRole("img", { name: "2 generic mana", exact: true })).toBeVisible();
  await expect(cost.getByRole("img", { name: "white or black mana", exact: true })).toBeVisible();
  await expect(cost.getByRole("img", { name: "black Phyrexian mana", exact: true })).toBeVisible();
  await expect(cost.getByRole("img", { name: "snow mana", exact: true })).toBeVisible();
  expect((await rawObject(page)).mana_cost).toBe("2#wb-#bp-p");
});

test("product BBCode renders supported nesting and keeps unfamiliar tags literal", async ({ page }) => {
  await openCatalog(page);
  await page.locator("#include-other").check();
  await chooseName(page, "Testing Bundle");
  const rules = page.locator("#rules-text");
  await expect(rules.locator("b")).toHaveText("Toolkit contents");
  await expect(rules.locator("b > i")).toHaveText("contents");
  await expect(rules).toContainText("[u]Unknown[/u] [/b] <Token.Name=Faction>.");
  expect((await rawObject(page)).rules_text).toContain("[b]Toolkit [i]contents[/i][/b]");
});

test("accent-insensitive search preserves Unicode names and nested source fields", async ({ page }) => {
  await openCatalog(page);
  await chooseName(page, "Eowyn", "Éowyn, Shieldmaiden");
  const object = await rawObject(page);
  expect(object.name).toBe("Éowyn, Shieldmaiden");
  expect(object.mtgo.PRINTED_STATS).toEqual({ POWER: "*", TOUGHNESS: "X" });
});

test("an unavailable CDN image leaves card details and the source link usable", async ({ page }) => {
  await page.route("https://mtgo.patch.daybreakgames.com/**", (route) => route.fulfill({ status: 404, body: "Missing" }));
  await openCatalog(page);
  await chooseName(page, "Mystical Tutor");
  await expect(page.locator("#art-status")).toHaveText("Artwork could not be loaded");
  await expect(page.locator("#art-link")).toBeVisible();
  await expect(page.locator("#rules-text")).toContainText("Search your library");
});

test("a removed detail bundle refreshes the manifest once and recovers the selection", async ({ page }) => {
  const manifestRequests = [];
  await page.route("**/data/current.json*", async (route) => {
    // Simulate an older cached manifest whose details a newer deployment removed.
    manifestRequests.push(new URL(route.request().url()));
    await route.fulfill({ json: { ...manifest,
      schema_version: manifestRequests.length === 1 ? 1 : 2,
      shards: manifestRequests.length === 1 ? "data/removed-bundle/" : manifest.shards,
    } });
  });

  await openCatalog(page);
  await chooseName(page, "Mystical Tutor");
  expect((await rawObject(page)).id).toBe(101);
  expect(manifestRequests).toHaveLength(2);
  expect(manifestRequests[1].searchParams.has("reload")).toBe(true);
  await expect(page.locator("#retry")).toBeHidden();
});

test("a late previous detail response cannot replace the newer card selection", async ({ page }) => {
  await page.addInitScript(() => {
    // Force a late response to finish even when cancellation cannot stop delivery.
    const fetchNormally = window.fetch.bind(window);
    window.fetch = (input, options) => {
      const url = new URL(input instanceof Request ? input.url : String(input), location.href);
      if (/\/data\/.+\/[0-9a-f]{2}\.json$/.test(url.pathname)) {
        return fetchNormally(input, { ...options, signal: undefined });
      }
      return fetchNormally(input, options);
    };
  });

  let releaseFirst;
  let firstRequested;
  const allowFirstResponse = new Promise((resolve) => { releaseFirst = resolve; });
  const firstRequest = new Promise((resolve) => { firstRequested = resolve; });
  let heldUrl;
  await page.route(/\/data\/.+\/[0-9a-f]{2}\.json$/, async (route) => {
    // Deliver the first selection only after a different card has rendered.
    if (!heldUrl) {
      heldUrl = route.request().url();
      firstRequested();
      const response = dataResponse(new URL(heldUrl));
      await allowFirstResponse;
      await route.fulfill(response);
    } else {
      await route.fallback();
    }
  });

  try {
    await openCatalog(page);
    await page.locator("#card-search").fill("Mystical Tutor");
    await page.getByRole("option", { name: "Mystical Tutor", exact: true }).click();
    await firstRequest;
    await chooseName(page, "Delver of Secrets");
    const lateResponse = page.waitForResponse((response) => response.url() === heldUrl);
    releaseFirst();
    await (await lateResponse).finished();
    await page.evaluate(() => new Promise((resolve) => requestAnimationFrame(() => requestAnimationFrame(resolve))));
    await expect(page.locator("#card-name")).toHaveText("Delver of Secrets");
    expect((await rawObject(page)).id).toBe(201);
    await expect(page).toHaveURL(/name=Delver\+of\+Secrets/);
  } finally {
    releaseFirst();
  }
});

test.describe("Vanguard gallery", () => {
  // Render the production template with enough portraits to scroll well beyond the viewport.
  const env = new Environment();
  env.undefinedBehavior = "strict";
  env.addTemplate("vanguards.html", readFileSync(new URL("../../templates/vanguards.html", import.meta.url), "utf8"));
  const vanguards = Array.from({ length: 101 }, (_, i) => {
    const id = 901 + i;
    const title = i === 0 ? "Éowyn & Co." : `Portrait ${i}`;
    return {
      id, title, name: `Avatar - ${title}`, set: "VAN", artist: null,
      art_url: `//${artworkHost}/${id}_avatar.jpg`, rules: null, hand: null, life: null,
      animated: i === 1 || i === 2, preview: i === 1 ? "assets/preview.webp" : null,
    };
  });
  Object.assign(vanguards[0], {
    set: "CC", artist: "Renée", hand: 1, life: -2, rules: "{U}: Draw a card.\\n@iLiteral <img>@i",
  });
  const html = env.renderTemplate("vanguards.html", {
    application_version: manifest.application_version, has_avatars: true, vanguards,
  });

  test.beforeEach(async ({ page }) => {
    await page.route((url) => url.pathname === "/mtgoxml/vanguards/",
      (route) => route.fulfill({ contentType: "text/html; charset=utf-8", body: html }));
  });

  test("searches the catalog and opens the exact card with its original name", async ({ page }) => {
    await openCatalog(page);
    await page.getByRole("link", { name: "Vanguard gallery" }).click();
    const search = page.getByRole("searchbox");
    await expect(search).toBeVisible();
    await expect(page.getByRole("listitem")).toHaveCount(vanguards.length);
    await expect(page.locator("#gallery img").first()).toHaveAttribute("loading", "eager");
    await expect(page.locator("#gallery img").last()).toHaveAttribute("loading", "lazy");
    await page.locator("fieldset").getByText("Cosmetic").click();
    await expect(page.getByRole("listitem")).toHaveCount(vanguards.length - 1);
    await page.locator("fieldset").getByText("With rules").click();
    await expect(page.locator("#gallery li")).toHaveCount(1);
    await search.fill("renee");
    await expect(page.locator(".name")).toHaveText("Éowyn & Co.");
    await search.fill("Avatar - Eowyn");
    await page.reload();
    await expect(search).toHaveValue("Avatar - Eowyn");
    await expect(page.getByRole("radio", { name: /With rules/ })).toBeChecked();
    await page.locator("#gallery a").click();
    const viewer = page.getByRole("dialog");
    await expect(viewer).toContainText("Art by Renée");
    await expect(viewer).toContainText("Starting hand size change: +1");
    await expect(viewer).toContainText("Starting life total change: -2");
    await expect(viewer.getByRole("img", { name: "blue mana" })).toBeVisible();
    await expect(viewer.locator("#rules i")).toHaveText("Literal <img>");
    await expect(viewer.locator("#rules img")).toHaveCount(0);
    await expect(viewer.getByLabel("Next Vanguard")).toBeDisabled();
    await viewer.getByRole("link", { name: "View in card browser" }).click();
    await expect(page.locator("#card-name")).toHaveText("Avatar - Éowyn & Co.");
    await expect(page.locator("#printing")).toHaveValue("901");
    await expect(page.locator("#include-other")).not.toBeChecked();
    await expect(page.locator('#card-fields dt:text-is("Card types") + dd')).toHaveText("Vanguard");
    await expect(page.locator('#card-fields dt:text-is("Vanguard")')).toHaveCount(0);
    await expect(page.locator('#card-fields dt:text-is("Starting hand size change") + dd')).toHaveText("+1");
    await expect(page.locator('#card-fields dt:text-is("Starting life total change") + dd')).toHaveText("-2");
  });

  test("shows all portraits together and restores focus at the end of the grid", async ({ page }) => {
    await page.setViewportSize({ width: 375, height: 812 });
    await page.goto("./vanguards/?sort=reverse&page=2");
    await expect(page).toHaveURL(/\?sort=reverse$/);
    await expect(page.getByRole("listitem")).toHaveCount(vanguards.length);
    await expect(page.getByRole("button", { name: /^(Previous|Next)$/ })).toHaveCount(0);
    await expect(page.locator(".name").first()).toHaveText("Portrait 100");
    await page.locator("#gallery a").first().press("Enter");
    await page.getByRole("button", { name: "Previous Vanguard" }).click();
    await expect(page.locator("#position")).toHaveText("101 of 101");
    await page.keyboard.press("ArrowRight");
    await expect(page.locator("#title")).toHaveText("Portrait 100");
    await page.keyboard.press("ArrowLeft");
    await page.keyboard.press("Escape");
    await expect(page.locator("#gallery a").last()).toBeFocused();
    await expect(page.locator("#gallery a").last()).toBeInViewport();
    await expect(page).toHaveURL(/\?sort=reverse$/);
    await page.getByLabel("Sort by").selectOption("name");
    await expect(page.locator(".name").first()).toHaveText("Éowyn & Co.");
    await page.getByRole("searchbox").fill("941");
    await expect(page.locator(".name")).toHaveText("Portrait 40");
    await page.locator("fieldset").getByText("With rules").click();
    await page.getByRole("button", { name: "Clear filters" }).click();
    await expect(page).toHaveURL(/\/mtgoxml\/vanguards\/$/);
    await expect(page.getByRole("listitem")).toHaveCount(vanguards.length);
    await expect(page.getByRole("searchbox")).toBeFocused();
  });

  test("requests previews on play and keeps unrendered avatars browsable", async ({ page }) => {
    const requests = [];
    await page.route("**/avatars/assets/preview.webp", (route) => {
      requests.push(route.request().url());
      return route.fulfill({ contentType: "image/svg+xml", body: previewImage });
    });
    await page.goto("./vanguards/?type=animated");
    await expect(page.locator("#gallery li")).toHaveCount(2);
    await page.locator("#gallery a").first().click();
    expect(requests).toEqual([]);
    await page.getByRole("button", { name: "Play animation" }).click();
    await expect(page.locator("#portrait img")).toHaveAttribute("src", "../avatars/assets/preview.webp");
    await expect(page.locator("#preview-status")).toBeEmpty();
    expect(requests).toEqual([`${localOrigin}/mtgoxml/avatars/assets/preview.webp`]);
    await page.getByRole("button", { name: "Show still" }).click();
    await expect(page.locator("#portrait img")).toHaveAttribute("src", /902_avatar\.jpg$/);
    await page.getByRole("button", { name: "Next Vanguard" }).click();
    await expect(page.locator("#preview-status")).toHaveText("Animation preview unavailable.");
    await expect(page.locator("#animate")).toBeHidden();
  });

  test("retries missing CDN artwork without losing the rules or link", async ({ page }) => {
    const image = "**/901_avatar.jpg";
    await page.route(image, (route) => route.fulfill({ status: 404 }));
    await page.goto("./vanguards/?q=901");
    await expect(page.locator("#gallery .art")).toHaveText("Artwork unavailable");
    await page.locator("#gallery a").click();
    await expect(page.locator("#portrait")).toHaveText("Artwork unavailable");
    await expect(page.locator("#rules")).toContainText("Draw a card.");
    await expect(page.locator("#card-link")).toBeVisible();
    await page.unroute(image);
    await page.getByRole("button", { name: "Retry artwork" }).click();
    await expect.poll(() => page.locator("#portrait img").evaluate((img) => img.naturalWidth)).toBe(16);
    await page.getByRole("button", { name: "Close" }).click();
    await expect(page.locator("#gallery .art img")).toBeVisible();
  });

  test("keeps the complete list and exact links usable without the gallery script", async ({ page }) => {
    await page.route("**/vanguards.js", (route) => route.abort());
    await page.goto("./vanguards/");
    await expect(page.getByRole("searchbox")).toBeHidden();
    await expect(page.locator("#gallery li")).toHaveCount(vanguards.length);
    await page.locator("#gallery a").first().click();
    await expect(page.locator("#card-name")).toHaveText("Avatar - Éowyn & Co.");
    await expect(page.locator("#printing")).toHaveValue("901");
  });
});
