const all = (selector) => [...document.querySelectorAll(selector)];
for (const button of all(".copy")) {
  button.onclick = async () => {
    const code = button.closest(".snippet").querySelector("code");
    try {
      await navigator.clipboard.writeText(code.textContent);
      button.textContent = "已复制";
    } catch {
      const selection = window.getSelection();
      selection.selectAllChildren(code);
      button.textContent = "请手动复制";
    }
    setTimeout(() => { button.textContent = "复制"; }, 1900);
  };
}
const links = all("nav a");
function trackSection() {
  const atEnd = window.scrollY + window.innerHeight >= document.documentElement.scrollHeight - 2;
  const current = links.filter((a) => document.querySelector(a.hash).getBoundingClientRect().top < 145);
  const active = atEnd ? links.at(-1) : current.at(-1) || links[0];
  if (active.hasAttribute("aria-current")) return;
  for (const item of links) item.removeAttribute("aria-current");
  active.setAttribute("aria-current", "location");
  const nav = active.parentElement;
  if (nav.scrollHeight > nav.clientHeight) {
    const rect = active.getBoundingClientRect();
    const bounds = nav.getBoundingClientRect();
    if (rect.bottom > bounds.bottom) nav.scrollTop += rect.bottom - bounds.bottom;
    if (rect.top < bounds.top) nav.scrollTop += rect.top - bounds.top;
  }
  if (nav.scrollWidth > nav.clientWidth) {
    nav.scrollLeft += active.getBoundingClientRect().left - nav.getBoundingClientRect().left - 12;
  }
}
window.addEventListener("scroll", trackSection, { passive: true });
trackSection();
