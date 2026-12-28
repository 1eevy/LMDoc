import { lift, setBlockType, toggleMark, wrapIn } from "prosemirror-commands";
import { Fragment, Slice } from "prosemirror-model";
import { TextSelection, type Command } from "prosemirror-state";
import { canSplit } from "prosemirror-transform";
import { t } from "../i18n";
import { lmdocSchema } from "../schema";
import { openInputModal } from "../ui/inputModal";

/**
 * Splits a `list_item` on `Enter` (or lifts an empty `list_item` out of the list).
 */
export const splitListItem: Command = (state, dispatch) => {
  const { $from, $to } = state.selection;
  const listItemType = lmdocSchema.nodes.list_item;

  let itemDepth = -1;
  for (let d = $from.depth; d > 0; d--) {
    if ($from.node(d).type === listItemType) {
      itemDepth = d;
      break;
    }
  }
  if (itemDepth < 0) return false;
  if ($to.depth < itemDepth || $from.node(itemDepth) !== $to.node(itemDepth)) {
    return false;
  }

  const itemNode = $from.node(itemDepth);
  if (
    itemNode.childCount === 1 &&
    itemNode.firstChild?.type === lmdocSchema.nodes.paragraph &&
    itemNode.firstChild.content.size === 0
  ) {
    return lift(state, dispatch);
  }

  const tr = state.tr.deleteSelection();
  const typesAfter = [
    { type: listItemType },
    { type: lmdocSchema.nodes.paragraph },
  ];
  if (!canSplit(tr.doc, tr.selection.from, 2, typesAfter)) {
    if (dispatch) {
      const insertPos = $from.after(itemDepth);
      const newItem = listItemType.create(null, lmdocSchema.nodes.paragraph.create());
      dispatch(tr.replaceRange(insertPos, insertPos, new Slice(Fragment.from(newItem), 0, 0)));
    }
    return true;
  }

  if (dispatch) {
    dispatch(tr.split(tr.selection.from, 2, typesAfter).scrollIntoView());
  }
  return true;
};

/**
 * Indents (sinks) the current `list_item` into the previous sibling `list_item` (`Tab`).
 * Merges into an existing trailing nested list of the same type instead of creating duplicate
 * sibling sublists, and restores cursor placement inside the indented item.
 */
export const indentListItem: Command = (state, dispatch) => {
  const { $from } = state.selection;
  const listItemType = lmdocSchema.nodes.list_item;

  let itemDepth = -1;
  for (let d = $from.depth; d > 0; d--) {
    if ($from.node(d).type === listItemType) {
      itemDepth = d;
      break;
    }
  }
  if (itemDepth < 2) return false;

  const listDepth = itemDepth - 1;
  const listNode = $from.node(listDepth);
  const indexInList = $from.index(listDepth);
  if (indexInList === 0) return false;

  if (dispatch) {
    const itemPos = $from.before(itemDepth);
    const itemEnd = $from.after(itemDepth);
    const currentItem = $from.node(itemDepth);
    const prevItem = listNode.child(indexInList - 1);
    const cursorOffsetInItem = Math.max(1, $from.pos - itemPos);

    const tr = state.tr.delete(itemPos, itemEnd);
    const prevItemEnd = tr.mapping.map(itemPos) - 1;
    let newItemPos: number;

    if (prevItem.lastChild && prevItem.lastChild.type === listNode.type) {
      // Append into the previous item's existing nested list of the same type
      newItemPos = prevItemEnd - 1;
      tr.insert(newItemPos, currentItem);
    } else {
      const nestedList = listNode.type.create(listNode.attrs, currentItem);
      tr.insert(prevItemEnd, nestedList);
      newItemPos = prevItemEnd + 1;
    }

    const targetPos = Math.min(tr.doc.content.size, newItemPos + cursorOffsetInItem);
    tr.setSelection(TextSelection.near(tr.doc.resolve(targetPos)));
    dispatch(tr.scrollIntoView());
  }
  return true;
};

/**
 * Outdents (lifts) the current `list_item` one level up (`Shift-Tab`).
 */
export const outdentListItem: Command = (state, dispatch) => {
  const { $from } = state.selection;
  for (let d = $from.depth; d > 0; d--) {
    if ($from.node(d).type === lmdocSchema.nodes.list_item) {
      return lift(state, dispatch);
    }
  }
  return false;
};

/** Wraps current selection in a bullet list (or lifts out if already inside one). */
export const toggleBulletList: Command = (state, dispatch) => {
  const { $from } = state.selection;
  for (let d = $from.depth; d > 0; d--) {
    if ($from.node(d).type === lmdocSchema.nodes.bullet_list) {
      return lift(state, dispatch);
    }
  }
  return wrapIn(lmdocSchema.nodes.bullet_list)(state, dispatch);
};

/** Wraps current selection in an ordered list (or lifts out if already inside one). */
export const toggleOrderedList: Command = (state, dispatch) => {
  const { $from } = state.selection;
  for (let d = $from.depth; d > 0; d--) {
    if ($from.node(d).type === lmdocSchema.nodes.ordered_list) {
      return lift(state, dispatch);
    }
  }
  return wrapIn(lmdocSchema.nodes.ordered_list, { start: 1 })(state, dispatch);
};

/** Toggles code block on current block. */
export const toggleCodeBlock: Command = (state, dispatch) => {
  if (state.selection.$from.parent.type === lmdocSchema.nodes.code_block) {
    return setBlockType(lmdocSchema.nodes.paragraph)(state, dispatch);
  }
  return setBlockType(lmdocSchema.nodes.code_block, { language: "text" })(state, dispatch);
};

/** Prompts for a URL via a WKWebView-safe modal and toggles a hyperlink mark. */
export const toggleLink: Command = (state, dispatch, view) => {
  const linkMark = lmdocSchema.marks.link;
  const { from, to, empty } = state.selection;
  if (!empty && state.doc.rangeHasMark(from, to, linkMark)) {
    return toggleMark(linkMark)(state, dispatch);
  }
  if (!dispatch) return true;
  openInputModal({
    title: t("插入超链接", "Insert Link"),
    placeholder: "https://...",
    initialValue: "https://",
    confirmLabel: t("应用链接", "Apply Link"),
    onConfirm: (href) => {
      const trimmed = href.trim();
      if (!trimmed) return;
      const curState = view ? view.state : state;
      const curDispatch = view ? view.dispatch : dispatch;
      toggleMark(linkMark, { href: trimmed })(curState, curDispatch);
      view?.focus();
    },
    onCancel: () => view?.focus(),
  });
  return true;
};

/** Wraps selection in a semantic blockquote (or lifts out if already inside one). */
export const wrapBlockquote: Command = (state, dispatch) => {
  const { $from } = state.selection;
  for (let d = $from.depth; d > 0; d--) {
    if ($from.node(d).type === lmdocSchema.nodes.blockquote) {
      return lift(state, dispatch);
    }
  }
  return wrapIn(lmdocSchema.nodes.blockquote)(state, dispatch);
};

/** Wraps selection in a semantic callout box (or lifts out if already inside one). */
export const wrapCallout: Command = (state, dispatch) => {
  const { $from } = state.selection;
  for (let d = $from.depth; d > 0; d--) {
    if ($from.node(d).type === lmdocSchema.nodes.callout) {
      return lift(state, dispatch);
    }
  }
  return wrapIn(lmdocSchema.nodes.callout, {
    kind: "note",
    title: t("说明", "Note"),
  })(state, dispatch);
};
