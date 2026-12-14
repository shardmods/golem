//! The recipe book: `ClientRecipeBook` (known recipes, highlights, collections per tab, built from
//! `ClientboundRecipeBookAdd/Remove/Settings`) and the `RecipeBookComponent` of the crafting and
//! furnace screens (`RecipeBookPage`, `RecipeButton`, the tabs, the filter button), as far as
//! they reach the wire: `ServerboundRecipeBookSeenRecipePacket` when a highlighted recipe is laid
//! out on a page, `ServerboundPlaceRecipePacket` when a recipe button is clicked,
//! `ServerboundRecipeBookChangeSettingsPacket` from the toggle and filter buttons.
//!
//! Which recipe of a multi-recipe button is current follows `SlotSelectTime`
//! (`floor(time / 30)`, `time` summing `getGameTimeDeltaTicks()` over the frames rendered while
//! the book is visible), from the frame times golem sees.
//!
//! The search box filters the tab's collections through the recipe search tree
//! (`SessionSearchTrees.updateRecipes`: the result items' tooltip lines and ids;
//! `golem_menu::search`). A right click on a button with several recipes opens
//! `OverlayRecipeComponent` (its recipes as 24x24 buttons; a left click there places one).

use super::screens::Screen;
use crate::client::Client;
use golem_menu::MenuKind;
use golem_proto::cb::RecipeDisplayEntry;
use golem_proto::item::RecipeDisplayValue;
use golem_proto::sb::{self, SbPlayPacket as SP};
use golem_proto::{HolderSet, Serverbound};
use std::collections::{HashMap, HashSet};

/// `RecipeBookCategories` registry ids (the same in 26.1.2, 26.2 and 26.3).
mod cat {
    pub const CRAFTING_BUILDING_BLOCKS: i32 = 0;
    pub const CRAFTING_REDSTONE: i32 = 1;
    pub const CRAFTING_EQUIPMENT: i32 = 2;
    pub const CRAFTING_MISC: i32 = 3;
    pub const FURNACE_FOOD: i32 = 4;
    pub const FURNACE_BLOCKS: i32 = 5;
    pub const FURNACE_MISC: i32 = 6;
    pub const BLAST_FURNACE_BLOCKS: i32 = 7;
    pub const BLAST_FURNACE_MISC: i32 = 8;
    pub const SMOKER_FOOD: i32 = 9;
}

/// `ExtendedRecipeBookCategory`: a `SearchRecipeBookCategory` (by `RecipeBookType` ordinal) or
/// a `RecipeBookCategory` (registry id).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Tab {
    Search(usize),
    Category(i32),
}

/// `SearchRecipeBookCategory.includedCategories()`
fn included(search: usize) -> &'static [i32] {
    match search {
        0 => &[cat::CRAFTING_EQUIPMENT, cat::CRAFTING_BUILDING_BLOCKS, cat::CRAFTING_MISC, cat::CRAFTING_REDSTONE],
        1 => &[cat::FURNACE_FOOD, cat::FURNACE_BLOCKS, cat::FURNACE_MISC],
        2 => &[cat::BLAST_FURNACE_BLOCKS, cat::BLAST_FURNACE_MISC],
        _ => &[cat::SMOKER_FOOD],
    }
}

/// The `TABS` of `CraftingRecipeBookComponent`, `FurnaceScreen`, `BlastFurnaceScreen`, `SmokerScreen`.
fn tabs(ty: usize) -> Vec<Tab> {
    use Tab::*;
    match ty {
        0 => vec![Search(0), Category(cat::CRAFTING_EQUIPMENT), Category(cat::CRAFTING_BUILDING_BLOCKS), Category(cat::CRAFTING_MISC), Category(cat::CRAFTING_REDSTONE)],
        1 => vec![Search(1), Category(cat::FURNACE_FOOD), Category(cat::FURNACE_BLOCKS), Category(cat::FURNACE_MISC)],
        2 => vec![Search(2), Category(cat::BLAST_FURNACE_BLOCKS), Category(cat::BLAST_FURNACE_MISC)],
        _ => vec![Search(3), Category(cat::SMOKER_FOOD)],
    }
}

/// `RecipeCollection`
#[derive(Clone, Debug, Default)]
pub struct Collection {
    entries: Vec<RecipeDisplayEntry>,
    craftable: HashSet<i32>,
    selected: HashSet<i32>,
}

impl Collection {
    fn has_craftable(&self) -> bool {
        !self.craftable.is_empty()
    }
    fn has_any_selected(&self) -> bool {
        !self.selected.is_empty()
    }
    fn is_craftable(&self, id: i32) -> bool {
        self.craftable.contains(&id)
    }
    /// `getSelectedRecipes(CRAFTABLE / ANY)`
    fn selected_recipes(&self, craftable_only: bool) -> Vec<i32> {
        self.entries.iter().map(|e| e.id).filter(|id| if craftable_only { self.craftable.contains(id) } else { self.selected.contains(id) }).collect()
    }
}

/// `ClientRecipeBook` (with the `RecipeBookSettings` of `RecipeBook`).
#[derive(Default)]
pub struct Book {
    /// `known`, a `HashMap<RecipeDisplayId, RecipeDisplayEntry>`: entries with their insertion
    /// sequence, so that iteration can follow Java's (bucket `id & (capacity - 1)`, then insertion
    /// order within a bucket; `RecipeDisplayId.hashCode()` is the index).
    known: Vec<(u64, RecipeDisplayEntry)>,
    /// the table length (0 before the first put; `clear()` keeps it)
    capacity: usize,
    seq: u64,
    highlight: HashSet<i32>,
    pub collections: Vec<Collection>,
    by_tab: HashMap<Tab, Vec<usize>>,
}

impl Book {
    pub fn clear(&mut self) {
        self.known.clear();
        self.highlight.clear();
    }
    /// `HashMap.put`
    fn add(&mut self, e: RecipeDisplayEntry) {
        if let Some(k) = self.known.iter_mut().find(|k| k.1.id == e.id) {
            k.1 = e;
            return;
        }
        if self.capacity == 0 {
            self.capacity = 16;
        }
        self.seq += 1;
        self.known.push((self.seq, e));
        // if (++size > threshold) resize()
        if self.known.len() > self.capacity * 3 / 4 {
            self.capacity *= 2;
        }
    }
    fn remove(&mut self, id: i32) {
        self.known.retain(|k| k.1.id != id);
        self.highlight.remove(&id);
    }
    /// `known.values()` in Java's iteration order.
    fn values(&self) -> Vec<&RecipeDisplayEntry> {
        let mask = self.capacity.max(1) as u32 - 1;
        let mut v: Vec<&(u64, RecipeDisplayEntry)> = self.known.iter().collect();
        v.sort_by_key(|(seq, e)| {
            let h = e.id as u32;
            ((h ^ (h >> 16)) & mask, *seq)
        });
        v.into_iter().map(|k| &k.1).collect()
    }
    pub fn will_highlight(&self, id: i32) -> bool {
        self.highlight.contains(&id)
    }
    /// `rebuildCollections()`
    fn rebuild(&mut self) {
        // categorizeAndGroupRecipes: per category, singles and groups in first-occurrence order
        let mut by_cat: HashMap<i32, Vec<Vec<RecipeDisplayEntry>>> = HashMap::new();
        let mut groups: HashMap<(i32, i32), (usize, usize)> = HashMap::new();
        for e in self.values() {
            let list = by_cat.entry(e.category).or_default();
            match e.group {
                None => list.push(vec![e.clone()]),
                Some(g) => match groups.get(&(e.category, g)) {
                    Some(&(_, i)) => list[i].push(e.clone()),
                    None => {
                        groups.insert((e.category, g), (0, list.len()));
                        list.push(vec![e.clone()]);
                    }
                },
            }
        }
        self.collections.clear();
        self.by_tab.clear();
        for (category, lists) in by_cat {
            let mut idx = Vec::new();
            for entries in lists {
                idx.push(self.collections.len());
                self.collections.push(Collection { entries, ..Default::default() });
            }
            self.by_tab.insert(Tab::Category(category), idx);
        }
        for s in 0..4 {
            let all: Vec<usize> = included(s).iter().flat_map(|c| self.by_tab.get(&Tab::Category(*c)).cloned().unwrap_or_default()).collect();
            self.by_tab.insert(Tab::Search(s), all);
        }
    }
    fn collection(&self, tab: Tab) -> Vec<usize> {
        self.by_tab.get(&tab).cloned().unwrap_or_default()
    }
}

// ───────────────────────────── StackedItemContents ─────────────────────────────

/// `StackedItemContents`: item id -> count.
#[derive(Clone, Debug, Default)]
pub struct Stacked(HashMap<i32, i32>);

impl Stacked {
    fn account(&mut self, s: &golem_item::ItemStack, max: Option<i32>, v: golem_proto::Version) {
        if !s.is_empty() {
            let n = s.count.min(max.unwrap_or_else(|| s.max_stack_size(v)));
            *self.0.entry(s.item).or_default() += n;
        }
    }
    /// `accountSimpleStack`: only `Inventory.isUsableForCrafting` stacks.
    fn account_simple(&mut self, s: &golem_item::ItemStack, v: golem_proto::Version) {
        if !s.is_damaged(v) && !s.is_enchanted(v) && !s.has(golem_item::Kind::CustomName, v) {
            self.account(s, None, v);
        }
    }
    /// `canCraft(ingredients, null)`: one unit of an accepted item per ingredient, each item used
    /// at most its count (`StackedContents.RecipePicker.tryPick(1)`, an augmenting-path matching:
    /// whether a full assignment exists does not depend on the order it tries items in).
    fn can_craft(&self, ingredients: &[Vec<i32>]) -> bool {
        let items: Vec<(i32, i32)> = self.0.iter().filter(|(_, n)| **n > 0).map(|(i, n)| (*i, *n)).collect();
        let accepts: Vec<Vec<usize>> = ingredients.iter().map(|ids| (0..items.len()).filter(|&k| ids.contains(&items[k].0)).collect()).collect();
        let mut assigned: Vec<Option<usize>> = vec![None; ingredients.len()];
        let mut load = vec![0i32; items.len()];
        fn augment(g: usize, accepts: &[Vec<usize>], items: &[(i32, i32)], assigned: &mut [Option<usize>], load: &mut [i32], seen: &mut [bool]) -> bool {
            for &k in &accepts[g] {
                if seen[k] {
                    continue;
                }
                seen[k] = true;
                if load[k] < items[k].1 {
                    load[k] += 1;
                    assigned[g] = Some(k);
                    return true;
                }
                // move an ingredient that holds this item elsewhere (k's load stays the same)
                for j in 0..assigned.len() {
                    if assigned[j] == Some(k) && augment(j, accepts, items, assigned, load, seen) {
                        assigned[g] = Some(k);
                        return true;
                    }
                }
            }
            false
        }
        for g in 0..ingredients.len() {
            let mut seen = vec![false; items.len()];
            if !augment(g, &accepts, &items, &mut assigned, &mut load, &mut seen) {
                return false;
            }
        }
        true
    }
}

// ───────────────────────────── RecipeBookComponent ─────────────────────────────

/// `RecipeBookComponent` of one screen (`AbstractRecipeBookScreen`).
#[derive(Clone, Debug)]
pub struct Component {
    /// `RecipeBookType` ordinal: crafting, furnace, blast furnace, smoker.
    pub ty: usize,
    pub visible: bool,
    /// `widthTooNarrow` (`width < 379`): the open book covers the container.
    pub narrow: bool,
    x_offset: i32,
    width: i32,
    height: i32,
    tabs: Vec<Tab>,
    selected_tab: Option<usize>,
    tab_pos: Vec<Option<(i32, i32)>>,
    stacked: Stacked,
    times_changed: u32,
    last_placed: Option<i32>,
    last_recipe: Option<(i32, usize)>,
    search_focused: bool,
    /// `searchBox` (EditBox xo + 25, yo + 13, 81x14, bordered: 73 pixels inside)
    search: super::editbox::EditBox,
    /// `lastSearch` (lowercased)
    last_search: String,
    /// `ignoreTextInput`: the chat key focused the box; its character is not typed
    ignore_text_input: bool,
    /// `OverlayRecipeComponent` when visible: its collection and buttons (x, y, recipe).
    overlay: Option<(usize, Vec<(i32, i32, i32)>)>,
    /// `time`: game-time ticks rendered while visible (`SlotSelectTime`)
    time: f32,
    // RecipeBookPage
    page_collections: Vec<usize>,
    current_page: i32,
    total_pages: i32,
    is_filtering: bool,
    /// per visible button: (collection, selected entries)
    buttons: Vec<(usize, Vec<i32>)>,
}

impl Component {
    pub fn new(ty: usize) -> Component {
        Component {
            ty,
            visible: false,
            narrow: false,
            x_offset: 0,
            width: 0,
            height: 0,
            tabs: tabs(ty),
            selected_tab: None,
            tab_pos: Vec::new(),
            stacked: Stacked::default(),
            times_changed: 0,
            last_placed: None,
            last_recipe: None,
            search_focused: false,
            search: super::editbox::EditBox::with_width(50, 73),
            last_search: String::new(),
            ignore_text_input: false,
            overlay: None,
            time: 0.0,
            page_collections: Vec::new(),
            current_page: 0,
            total_pages: 0,
            is_filtering: false,
            buttons: Vec::new(),
        }
    }
    fn xo(&self) -> i32 {
        (self.width - 147) / 2 - self.x_offset
    }
    fn yo(&self) -> i32 {
        (self.height - 166) / 2
    }
    /// `hasClickedOutside` of the component
    pub fn clicked_outside(&self, x: f64, y: f64, left: i32, top: i32, w: i32, h: i32) -> bool {
        if !self.visible {
            return true;
        }
        let (l, t) = (left as f64, top as f64);
        let outside = x < l || y < t || x >= l + w as f64 || y >= t + h as f64;
        let on_book = l - 147.0 < x && x < l && t < y && y < t + h as f64;
        // selectedTab.isHoveredOrFocused(): hovered at the last frame, taken as the cursor now
        let on_tab = self.selected_tab.and_then(|i| self.tab_pos.get(i).copied().flatten()).is_some_and(|(tx, ty)| x >= tx as f64 && y >= ty as f64 && x < (tx + 35) as f64 && y < (ty + 27) as f64);
        outside && !on_book && !on_tab
    }
}

/// The screen's component, if it has one.
fn comp(c: &mut Client) -> Option<&mut Component> {
    match &mut c.inventory.screen {
        Screen::Container(ui) => ui.book.as_mut(),
        _ => None,
    }
}

/// `fillStackedContents` of the inventory and `menu.fillCraftSlotsStackedContents`.
fn fill_stacked(c: &Client) -> (Stacked, u32) {
    let v = c.v;
    let mut s = Stacked::default();
    let Some(cont) = c.inventory.cont.as_ref() else { return (s, 0) };
    let inv = &cont.player.inventory;
    for it in inv.items.iter() {
        s.account_simple(it, v);
    }
    let m = cont.menu();
    for i in grid_slots(m.kind) {
        s.account_simple(m.item(&cont.player, i), v);
    }
    // furnaces: the client's container is a SimpleContainer (not StackedContentsCompatible)
    (s, inv.times_changed)
}

/// `getInputGridSlots()` of the crafting menus (the result slot is 0).
fn grid_slots(kind: MenuKind) -> std::ops::Range<usize> {
    match kind {
        MenuKind::Inventory => 1..5,
        MenuKind::Crafting => 1..10,
        _ => 0..0,
    }
}

/// `menu.getGridWidth/Height()` of the crafting menus.
fn grid(c: &Client) -> (i32, i32) {
    match c.inventory.cont.as_ref().map(|k| k.menu().kind) {
        Some(MenuKind::Crafting) => (3, 3),
        _ => (2, 2),
    }
}

fn resolve(c: &Client, sets: &[HolderSet]) -> Vec<Vec<i32>> {
    let env = c.inventory.env.as_ref();
    sets.iter()
        .map(|h| match h {
            HolderSet::Ids(ids) => ids.clone(),
            HolderSet::Tag(t) => env.and_then(|e| e.tag("item", t)).map(|t| t.ids.clone()).unwrap_or_default(),
        })
        .collect()
}

/// `selectMatchingRecipes()`: every tab's collections against the stacked contents.
fn select_matching(c: &mut Client) {
    let Some(b) = comp(c) else { return };
    let (ty, tabs, stacked) = (b.ty, b.tabs.clone(), b.stacked.clone());
    let (gw, gh) = grid(c);
    let mut todo: Vec<usize> = Vec::new();
    for t in tabs {
        todo.extend(c.inventory.recipes.collection(t));
    }
    for ci in todo {
        let entries = c.inventory.recipes.collections[ci].entries.clone();
        let mut sel = HashSet::new();
        let mut craft = HashSet::new();
        for e in &entries {
            let selected = match (&e.display, ty) {
                (RecipeDisplayValue::CraftingShaped { width, height, .. }, 0) => gw >= *width && gh >= *height,
                (RecipeDisplayValue::CraftingShapeless { ingredients, .. }, 0) => (gw * gh) as usize >= ingredients.len(),
                (RecipeDisplayValue::Furnace { .. }, 1..) => true,
                _ => false,
            };
            if selected {
                sel.insert(e.id);
                // RecipeDisplayEntry.canCraft
                if let Some(req) = &e.crafting_requirements {
                    if stacked.can_craft(&resolve(c, req)) {
                        craft.insert(e.id);
                    }
                }
            }
        }
        let col = &mut c.inventory.recipes.collections[ci];
        col.selected = sel;
        col.craftable = craft;
    }
}

/// `updateTabs(isFiltering)`: positions of the visible tabs.
fn update_tabs(c: &mut Client) {
    let Some(b) = comp(c) else { return };
    let tabs = b.tabs.clone();
    let (x, y0) = ((b.width - 147) / 2 - b.x_offset - 30, (b.height - 166) / 2 + 3);
    let vis: Vec<bool> = tabs.iter().map(|t| matches!(t, Tab::Search(_)) || c.inventory.recipes.collection(*t).iter().any(|&i| c.inventory.recipes.collections[i].has_any_selected())).collect();
    let Some(b) = comp(c) else { return };
    let mut index = 0;
    b.tab_pos = vis
        .iter()
        .map(|&v| {
            if v {
                index += 1;
                Some((x, y0 + 27 * (index - 1)))
            } else {
                None
            }
        })
        .collect();
}

/// `updateCollections(resetPage, isFiltering)` -> `RecipeBookPage.updateCollections`.
fn update_collections(c: &mut Client, reset_page: bool, filtering: bool) {
    let Some(b) = comp(c) else { return };
    let Some(sel) = b.selected_tab else { return };
    let tab = b.tabs[sel];
    let term = b.search.text();
    // the search tree (built over every collection) keeps the matching ones
    let found = if term.is_empty() { None } else { Some(search_collections(c, &golem_menu::search::lower(&term), &c.inventory.recipes.collection(tab))) };
    let book = &c.inventory.recipes;
    let list: Vec<usize> = book
        .collection(tab)
        .into_iter()
        .filter(|&i| book.collections[i].has_any_selected() && found.as_ref().is_none_or(|f| f.contains(&i)) && (!filtering || book.collections[i].has_craftable()))
        .collect();
    let Some(b) = comp(c) else { return };
    b.page_collections = list;
    b.is_filtering = filtering;
    b.total_pages = (b.page_collections.len() as f64 / 20.0).ceil() as i32;
    if b.total_pages <= b.current_page || reset_page {
        b.current_page = 0;
    }
    update_buttons_for_page(c);
}

/// `RecipeBookPage.updateButtonsForPage` -> `RecipeButton.init`: highlighted recipes laid out
/// on the page are shown (`LocalPlayer.removeRecipeHighlight` sends the seen packet).
fn update_buttons_for_page(c: &mut Client) {
    let Some(b) = comp(c) else { return };
    let start = 20 * b.current_page as usize;
    let cols: Vec<usize> = b.page_collections.iter().skip(start).take(20).copied().collect();
    let filtering = b.is_filtering;
    let mut buttons = Vec::new();
    let mut shown = Vec::new();
    for ci in cols {
        let fitting = c.inventory.recipes.collections[ci].selected_recipes(filtering);
        for &id in &fitting {
            if c.inventory.recipes.will_highlight(id) {
                shown.push(id);
            }
        }
        // (button.init runs recipeShown per button, before the next button)
        for id in shown.drain(..) {
            if c.inventory.recipes.highlight.remove(&id) {
                c.send(Serverbound::Play(SP::RecipeBookSeenRecipe(sb::RecipeBookSeenRecipe { recipe: id })));
            }
        }
        buttons.push((ci, fitting));
    }
    if let Some(b) = comp(c) {
        b.buttons = buttons;
    }
}

/// `init(width, height, minecraft, widthTooNarrow)` (from the screen's `init`).
pub(crate) fn init(c: &mut Client, width: i32, height: i32, narrow: bool) {
    let (_, times) = fill_stacked(c);
    let open = c.inventory.recipe_book;
    let Some(b) = comp(c) else { return };
    b.width = width;
    b.height = height;
    b.narrow = narrow;
    b.times_changed = times;
    b.visible = open[b.ty].0;
    if b.visible {
        init_visuals(c);
    }
}

/// `initVisuals()`
fn init_visuals(c: &mut Client) {
    let Some(ty) = comp(c).map(|b| b.ty) else { return };
    let filtering = c.inventory.recipe_book[ty].1;
    let (stacked, _) = fill_stacked(c);
    let Some(b) = comp(c) else { return };
    b.x_offset = if b.narrow { 0 } else { 86 };
    b.stacked = stacked;
    // a new searchBox keeping the old value (setValue: the cursor at the end), not focused
    let old = b.search.text();
    b.search = super::editbox::EditBox::with_width(50, 73);
    b.search.set_value(&old);
    b.search_focused = false;
    if b.selected_tab.is_none() {
        b.selected_tab = Some(0);
    }
    select_matching(c);
    update_tabs(c);
    update_collections(c, false, filtering);
}

/// `setVisible(visible)`: `book.setOpen` + `sendUpdateSettings`.
pub(crate) fn set_visible(c: &mut Client, visible: bool) {
    if visible {
        init_visuals(c);
    }
    let Some(b) = comp(c) else { return };
    b.visible = visible;
    if !visible {
        b.overlay = None;
    }
    let ty = b.ty;
    c.inventory.recipe_book[ty].0 = visible;
    send_settings(c, ty);
}

pub(crate) fn send_settings(c: &mut Client, ty: usize) {
    let (open, filtering) = c.inventory.recipe_book[ty];
    let book_type = match ty {
        0 => sb::RecipeBookType::Crafting,
        1 => sb::RecipeBookType::Furnace,
        2 => sb::RecipeBookType::BlastFurnace,
        _ => sb::RecipeBookType::Smoker,
    };
    c.send(Serverbound::Play(SP::RecipeBookChangeSettings(sb::RecipeBookChangeSettings { book_type, is_open: open, is_filtering: filtering })));
}

/// `tick()` (containerTick): follow the book data; refresh when the inventory changed.
pub(crate) fn tick(c: &mut Client) {
    let open = c.inventory.recipe_book;
    let Some(b) = comp(c) else { return };
    let should = open[b.ty].0;
    if b.visible != should {
        set_visible(c, should);
    }
    let times = c.inventory.cont.as_ref().map(|k| k.player.inventory.times_changed).unwrap_or(0);
    let Some(b) = comp(c) else { return };
    if b.visible {
        if times != b.times_changed {
            update_stacked(c);
            if let Some(b) = comp(c) {
                b.times_changed = times;
            }
        }
    }
}

/// `updateStackedContents()`
fn update_stacked(c: &mut Client) {
    let (stacked, _) = fill_stacked(c);
    let Some(b) = comp(c) else { return };
    b.stacked = stacked;
    let ty = b.ty;
    select_matching(c);
    let filtering = c.inventory.recipe_book[ty].1;
    update_collections(c, false, filtering);
}

/// `slotClicked(slot)` (after the screen's click): a crafting slot clears the last placement.
pub(crate) fn slot_clicked(c: &mut Client, slot: i32) {
    let crafting = {
        let Some(b) = comp(c) else { return };
        let ty = b.ty;
        let Some(cont) = c.inventory.cont.as_ref() else { return };
        let m = cont.menu();
        if ty == 0 {
            // isCraftingSlot: the result slot or an input grid slot
            slot == 0 || (slot >= 0 && grid_slots(m.kind).contains(&(slot as usize)))
        } else {
            (0..3).contains(&slot)
        }
    };
    if crafting {
        let Some(b) = comp(c) else { return };
        b.last_placed = None;
        if b.visible {
            update_stacked(c);
        }
    }
}

/// `recipesUpdated()` after a recipe-book packet while the screen is open.
pub(crate) fn recipes_updated(c: &mut Client) {
    let Some(b) = comp(c) else { return };
    let (visible, ty) = (b.visible, b.ty);
    select_matching(c);
    update_tabs(c);
    if visible {
        let filtering = c.inventory.recipe_book[ty].1;
        update_collections(c, false, filtering);
    }
}

fn over(x: f64, y: f64, bx: i32, by: i32, w: i32, h: i32) -> bool {
    x >= bx as f64 && y >= by as f64 && x < (bx + w) as f64 && y < (by + h) as f64
}

/// `tryPlaceRecipe(collection, recipe, useMaxItems)`
fn try_place(c: &mut Client, ci: usize, recipe: i32, max: bool) -> bool {
    let craftable = c.inventory.recipes.collections.get(ci).is_some_and(|k| k.is_craftable(recipe));
    let Some(b) = comp(c) else { return false };
    if !craftable && b.last_placed == Some(recipe) {
        return false;
    }
    b.last_placed = Some(recipe);
    let Some(id) = c.inventory.cont.as_ref().map(|k| k.menu().container_id) else { return false };
    // MultiPlayerGameMode.handlePlaceRecipe
    c.inventory.log_call("placeRecipe", vec![id as i64, recipe as i64, max as i64], vec![]);
    c.send(Serverbound::Play(SP::PlaceRecipe(sb::PlaceRecipe { container_id: id, recipe, use_max_items: max })));
    true
}

/// `RecipeBookComponent.mouseClicked(event, doubleClick)`; `button` is GLFW-numbered.
pub(crate) fn mouse_clicked(c: &mut Client, x: f64, y: f64, button: i32, shift: bool) -> bool {
    let spectator = c.inventory.cont.as_ref().is_some_and(|k| k.player.spectator);
    let Some(b) = comp(c) else { return false };
    if !b.visible || spectator {
        return false;
    }
    let (xo, yo) = (b.xo(), b.yo());
    // RecipeBookPage.mouseClicked
    let mut page_hit = false;
    let mut clicked: Option<(i32, usize)> = None;
    let mut open_overlay: Option<(usize, i32, i32)> = None;
    if let Some((ci, buttons)) = &b.overlay {
        // OverlayRecipeComponent.mouseClicked: left button on one of its buttons, else it closes
        let hit = if button == 0 { buttons.iter().find(|(bx, by, _)| over(x, y, *bx, *by, 24, 24)).map(|&(_, _, r)| r) } else { None };
        match hit {
            Some(r) => clicked = Some((r, *ci)),
            None => b.overlay = None,
        }
        page_hit = true;
    } else if button == 0 && b.total_pages > 1 && b.current_page < b.total_pages - 1 && over(x, y, xo + 93, yo + 137, 12, 17) {
        b.current_page += 1;
        update_buttons_for_page(c);
        return true;
    } else if button == 0 && b.total_pages > 1 && b.current_page > 0 && over(x, y, xo + 38, yo + 137, 12, 17) {
        b.current_page -= 1;
        update_buttons_for_page(c);
        return true;
    } else if button == 0 || button == 1 {
        for (i, (ci, entries)) in b.buttons.iter().enumerate() {
            if over(x, y, xo + 11 + 25 * (i as i32 % 5), yo + 31 + 25 * (i as i32 / 5), 25, 25) {
                page_hit = true;
                if button == 0 && !entries.is_empty() {
                    // getCurrentRecipe(): slotSelectTime.currentIndex() % size
                    let index = (b.time / 30.0).floor() as i32;
                    clicked = Some((entries[index.rem_euclid(entries.len() as i32) as usize], *ci));
                } else if button == 0 {
                } else if entries.len() != 1 {
                    open_overlay = Some((*ci, xo + 11 + 25 * (i as i32 % 5), yo + 31 + 25 * (i as i32 / 5)));
                }
                break;
            }
        }
    }
    if let Some((ci, bx, by)) = open_overlay {
        // overlay.init(collection, context, isFiltering, button.getX(), button.getY(),
        //              xo + imageWidth / 2, yo + 13 + imageHeight / 2, button.getWidth())
        let Some(b) = comp(c) else { return true };
        let filtering = b.is_filtering;
        let col = &c.inventory.recipes.collections[ci];
        let craftable = col.selected_recipes(true);
        let uncraftable: Vec<i32> = if filtering { Vec::new() } else { col.entries.iter().map(|e| e.id).filter(|id| col.selected.contains(id) && !col.craftable.contains(id)).collect() };
        let recipes: Vec<i32> = craftable.into_iter().chain(uncraftable).collect();
        let total = recipes.len() as i32;
        let max_row = if total <= 16 { 4 } else { 5 };
        let rows = (total as f32 / max_row as f32).ceil() as i32;
        let (center_x, center_y, w) = (xo + 147 / 2, yo + 13 + 166 / 2, 25.0f32);
        let (mut ox, mut oy) = (bx, by);
        let right = (ox + total.min(max_row) * 25) as f32;
        let max_left = (center_x + 50) as f32;
        if right > max_left {
            ox = (ox as f32 - w * ((right - max_left) / w) as i32 as f32) as i32;
        }
        let bottom = (oy + rows * 25) as f32;
        let max_bottom = (center_y + 50) as f32;
        if bottom > max_bottom {
            oy = (oy as f32 - w * ((bottom - max_bottom) / w).ceil()) as i32;
        }
        let top = oy as f32;
        let max_top = (center_y - 100) as f32;
        if top < max_top {
            oy = (oy as f32 - w * ((top - max_top) / w).ceil()) as i32;
        }
        let buttons = recipes.iter().enumerate().map(|(i, &r)| (ox + 4 + 25 * (i as i32 % max_row), oy + 5 + 25 * (i as i32 / max_row), r)).collect();
        if let Some(b) = comp(c) {
            b.overlay = Some((ci, buttons));
        }
    }
    if page_hit {
        if let Some((recipe, ci)) = clicked {
            if !try_place(c, ci, recipe, shift) {
                return false;
            }
            let Some(b) = comp(c) else { return true };
            b.last_recipe = Some((recipe, ci));
            if b.x_offset != 86 {
                set_visible(c, false);
            }
        }
        return true;
    }
    let Some(b) = comp(c) else { return false };
    // the search box (EditBox xo + 25, yo + 13, 81x14) and the magnifier icon left of it
    let (fx, fy) = (x.floor() as i32, y.floor() as i32);
    let magnifier = fx >= xo + 8 && fx < xo + 33 && fy >= yo + 13 && fy < yo + 27;
    if magnifier || (button == 0 && over(x, y, xo + 25, yo + 13, 81, 14)) {
        if !magnifier {
            // EditBox.onClick: textX = x + 4 (bordered)
            b.search.on_click(fx - (xo + 25 + 4), shift, false);
        }
        b.search_focused = true;
        return true;
    }
    b.search_focused = false;
    // the filter button (CycleButton xo + 110, yo + 12, 26x16)
    if button == 0 && over(x, y, xo + 110, yo + 12, 26, 16) {
        let ty = b.ty;
        let value = !c.inventory.recipe_book[ty].1;
        c.inventory.recipe_book[ty].1 = value;
        send_settings(c, ty);
        update_collections(c, false, value);
        return true;
    }
    // the tabs
    if button == 0 {
        let hit = b.tab_pos.iter().position(|p| p.is_some_and(|(tx, ty)| over(x, y, tx, ty, 35, 27)));
        if let Some(i) = hit {
            if b.selected_tab != Some(i) {
                b.selected_tab = Some(i);
                let ty = b.ty;
                let filtering = c.inventory.recipe_book[ty].1;
                update_collections(c, true, filtering);
            }
            return true;
        }
    }
    false
}

/// `RecipeBookComponent.keyPressed`: (handled). Escape on a narrow book is handled by the
/// caller; `key`/`mods` are GLFW-numbered.
pub(crate) fn key_pressed(c: &mut Client, key: i32, mods: u32, escape: bool, selection: bool, chat: bool, shift: bool) -> bool {
    let spectator = c.inventory.cont.as_ref().is_some_and(|k| k.player.spectator);
    let Some(b) = comp(c) else { return false };
    b.ignore_text_input = false;
    if !b.visible || spectator {
        return false;
    }
    if b.search_focused {
        // searchBox.keyPressed -> checkSearchStringUpdate; the focused box keeps every other
        // key but escape
        if b.search.key_pressed(key, mods).0 {
            check_search_string_update(c);
            return true;
        }
        if !escape {
            return true;
        }
    } else if chat {
        b.ignore_text_input = true;
        b.search_focused = true;
        return true;
    }
    if selection {
        if let Some((recipe, ci)) = b.last_recipe {
            return try_place(c, ci, recipe, shift);
        }
    }
    false
}

/// `keyReleased`: `ignoreTextInput = false`.
pub(crate) fn key_released(c: &mut Client) {
    if let Some(b) = comp(c) {
        b.ignore_text_input = false;
    }
}

/// `RecipeBookComponent.charTyped`: (handled).
pub(crate) fn char_typed(c: &mut Client, cp: u32) -> bool {
    let spectator = c.inventory.cont.as_ref().is_some_and(|k| k.player.spectator);
    let Some(b) = comp(c) else { return false };
    if b.ignore_text_input || !b.visible || spectator || !b.search_focused {
        return false;
    }
    if b.search.char_typed(cp).0 {
        check_search_string_update(c);
        return true;
    }
    false
}

/// `checkSearchStringUpdate()`: a changed (lowercased) search refreshes the collections.
fn check_search_string_update(c: &mut Client) {
    let Some(b) = comp(c) else { return };
    let text = golem_menu::search::lower(&b.search.text());
    if text != b.last_search {
        let ty = b.ty;
        b.last_search = text;
        let filtering = c.inventory.recipe_book[ty].1;
        update_collections(c, false, filtering);
    }
}

/// `SlotDisplay.resolveForStacks` of a recipe's result, each stack with whether it is a dye demo
/// (`DyedSlotDemo`: the target with a `dyed_color`, which a normal tooltip shows as "Dyed").
/// False for the kinds golem does not resolve (fuel lists, trimmed demos, potion variants).
fn result_stacks(slot: &golem_proto::item::SlotDisplayValue, c: &Client, out: &mut Vec<(golem_item::ItemStack, bool)>) -> bool {
    use golem_proto::item::SlotDisplayValue as S;
    match slot {
        S::Empty => true,
        S::Item(id) => {
            out.push((golem_item::ItemStack::new(*id, 1), false));
            true
        }
        S::ItemStack(t) => {
            out.push((t.to_stack(), false));
            true
        }
        S::Tag(h) => {
            for set in resolve(c, std::slice::from_ref(h)) {
                out.extend(set.into_iter().map(|id| (golem_item::ItemStack::new(id, 1), false)));
            }
            true
        }
        S::Composite(list) => list.iter().all(|d| result_stacks(d, c, out)),
        S::WithRemainder { input, .. } => result_stacks(input, c, out),
        // OnlyWithComponent: the source's stacks that have the component
        S::OnlyWithComponent(source, component) => {
            let mut all = Vec::new();
            let ok = result_stacks(source, c, &mut all);
            let kind = golem_item::Kind::from_id(c.v, *component);
            out.extend(all.into_iter().filter(|(st, _)| kind.is_some_and(|k| st.has(k, c.v))));
            ok
        }
        // WithAnyPotion: each displayed item with every potion's contents (the creative tabs hold
        // that stack for each potion)
        S::WithAnyPotion(inner) => {
            let mut items = Vec::new();
            let ok = result_stacks(inner, c, &mut items);
            let tabs = golem_menu::creative_tabs::tabs(c.v);
            for (st, _) in items {
                out.extend(tabs.stacks.iter().filter(|x| x.item == st.item && x.has(golem_item::Kind::PotionContents, c.v)).map(|x| (x.clone(), false)));
            }
            ok
        }
        // DyedSlotDemo: the targets dyed with each dye (applyDemoTransformation, at most 16)
        S::Dyed { dye, target } => {
            let (mut dyes, mut targets) = (Vec::new(), Vec::new());
            let ok = result_stacks(dye, c, &mut dyes) && result_stacks(target, c, &mut targets);
            if !dyes.is_empty() {
                let n = (targets.len() * dyes.len()).min(16);
                out.extend((0..n).map(|i| (targets[i % targets.len()].0.clone(), true)));
            }
            ok
        }
        _ => false,
    }
}

/// `SessionSearchTrees.recipes().search(text)` over every collection: the indices (into
/// `ClientRecipeBook` collections) of the matching ones. Only collections of the tab being
/// filtered (`shown`) can change what is shown, so only theirs report an unresolved result.
fn search_collections(c: &mut Client, text: &str, shown: &[usize]) -> std::collections::HashSet<usize> {
    let tabs = golem_menu::creative_tabs::tabs(c.v);
    let Some(env) = c.inventory.env.as_ref() else { return Default::default() };
    let mut names = Vec::new();
    let mut ids = Vec::new();
    let mut unknown: Option<String> = None;
    for (ci, col) in c.inventory.recipes.collections.iter().enumerate() {
        let report = shown.contains(&ci);
        let (mut n, mut i) = (Vec::new(), Vec::new());
        for e in &col.entries {
            let result = match &e.display {
                RecipeDisplayValue::CraftingShapeless { result, .. } | RecipeDisplayValue::CraftingShaped { result, .. } | RecipeDisplayValue::Furnace { result, .. } | RecipeDisplayValue::Stonecutter { result, .. } | RecipeDisplayValue::Smithing { result, .. } => result,
            };
            let mut stacks = Vec::new();
            if !result_stacks(result, c, &mut stacks) && report && unknown.is_none() {
                unknown = Some(format!("{result:?}").chars().take(120).collect());
            }
            for (s, dyed) in stacks {
                match tabs.normal_tooltip(&s) {
                    Some(lines) => n.extend(lines.iter().cloned()),
                    None if report && unknown.is_none() => unknown = Some(format!("{:?}", s).chars().take(160).collect()),
                    None => {}
                }
                if dyed {
                    // DyedItemColor.addToTooltip (normal flag): "item.dyed"
                    n.push(golem_menu::lang::translate(c.v, "item.dyed", "Dyed").to_owned());
                }
                i.push(env.regs.name(golem_item::Reg::ITEM, s.item).unwrap_or("").to_owned());
            }
        }
        names.push(n);
        ids.push(i);
    }
    if let Some(u) = unknown {
        c.inventory.mismatch(format!("recipe book: search over a result whose tooltip golem does not have: {u}"));
    }
    golem_menu::search::SearchTree::full_text(names, ids).search(text).into_iter().collect()
}

/// A rendered frame (`extractRenderState`): `time += a` while visible and control is up.
pub(crate) fn frame(c: &mut Client, delta_ticks: f32) {
    if let Some(b) = comp(c) {
        if b.visible {
            b.time += delta_ticks;
        }
    }
}

/// `ClientPacketListener.handleRecipeBookAdd/Remove/Settings` -> `refreshRecipeBook`.
pub(crate) fn on_packet(c: &mut Client, p: &golem_proto::cb::CbPlayPacket) -> bool {
    use golem_proto::cb::CbPlayPacket as CP;
    match p {
        CP::RecipeBookAdd(p) => {
            if p.replace {
                c.inventory.recipes.clear();
            }
            for e in &p.entries {
                c.inventory.recipes.add(e.contents.clone());
                // Entry.highlight(): flag bit 2 (notification is bit 1)
                if e.flags & 2 != 0 {
                    c.inventory.recipes.highlight.insert(e.contents.id);
                }
            }
        }
        CP::RecipeBookRemove(p) => {
            for id in &p.recipes {
                c.inventory.recipes.remove(*id);
            }
        }
        CP::RecipeBookSettings(p) => {
            c.inventory.recipe_book = [
                (p.crafting.open, p.crafting.filtering),
                (p.furnace.open, p.furnace.filtering),
                (p.blast_furnace.open, p.blast_furnace.filtering),
                (p.smoker.open, p.smoker.filtering),
            ];
        }
        _ => return false,
    }
    c.inventory.recipes.rebuild();
    recipes_updated(c);
    true
}
