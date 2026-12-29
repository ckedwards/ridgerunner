// What a click by an agent's tool lands on: a function of the element's
// selector, answering with JSON. The app clicks at `at`, in device pixels, as
// the mouse would. An option is chosen here instead, as a list of them opens
// outside the page, where a click can't reach.
(selector => {
  const answer = () => {
    const describe = e => {
      const id = e.id ? `#${e.id}` : "";
      const classes = [...e.classList].map(c => `.${c}`).join("");
      const text = (e.innerText || "").trim().replace(/\s+/g, " ");
      const name = `${e.localName}${id}${classes}`.slice(0, 80);
      return text ? `${name} ("${text.slice(0, 40)}${text.length > 40 ? "…" : ""}")` : name;
    };
    const element = document.querySelector(selector);
    if (!element) return { error: `nothing matches ${selector}` };

    if (element.localName === "option") {
      const list = element.closest("select");
      if (!list) return { error: `${selector} is an option of no list` };
      if (element.matches(":disabled") || list.matches(":disabled"))
        return { error: `${selector} is disabled` };
      const before = element.selected;
      element.selected = list.multiple ? !before : true;
      if (element.selected !== before) {
        list.dispatchEvent(new Event("input", { bubbles: true, composed: true }));
        list.dispatchEvent(new Event("change", { bubbles: true }));
      }
      return { chosen: `${element.selected ? "Chose" : "Unchose"} "${element.label}"` };
    }
    if (element.localName === "select" && !element.multiple && element.size <= 1)
      return {
        error: `${selector} is a list, which opens outside the page: click the option to choose, ` +
          `such as \`${selector} option:nth-of-type(2)\``,
      };

    element.scrollIntoView({ block: "center", inline: "center", behavior: "instant" });
    // The first line's box: the middle of a link over two lines can be beside it.
    const box = [...element.getClientRects()].find(r => r.width > 0 && r.height > 0);
    if (!box) return { error: `${selector} matches ${describe(element)}, which isn't visible` };
    const x = box.left + box.width / 2;
    const y = box.top + box.height / 2;
    const hit = document.elementFromPoint(x, y);
    if (!hit) return { error: `${selector} can't be scrolled into view` };
    // A box hidden under its own label is clicked through it.
    if (!element.contains(hit) && hit.closest("label")?.control !== element)
      return { error: `${selector} is covered by ${describe(hit)}, which would take the click` };
    return { at: [x * devicePixelRatio, y * devicePixelRatio] };
  };
  return JSON.stringify(answer());
})
