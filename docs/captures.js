"use strict";

(() => {
  const dialog = document.querySelector("#capture-lightbox");
  if (typeof dialog.showModal !== "function") return;

  const image = document.querySelector("#capture-lightbox-image");
  const title = document.querySelector("#capture-lightbox-title");
  const count = document.querySelector("#capture-lightbox-count");
  const caption = document.querySelector("#capture-lightbox-caption");
  const original = document.querySelector("#capture-lightbox-original");
  const provenance = document.querySelector("#capture-lightbox-provenance");
  const message = document.querySelector("#capture-lightbox-message");
  let links = [];
  let index = 0;
  let opener;

  function show(next) {
    index = (next + links.length) % links.length;
    const link = links[index];
    const source = link.querySelector("img");
    const description = link.closest("figure").querySelector("figcaption");
    image.hidden = true;
    message.hidden = false;
    message.textContent = "Loading capture…";
    title.textContent = description.querySelector("strong").textContent;
    caption.textContent = description.textContent;
    caption.hidden = description.textContent.trim() === title.textContent;
    count.textContent = `${index + 1} / ${links.length}`;
    original.href = link.href;
    if (provenance) provenance.href = link.closest("figure").dataset.provenance;
    image.alt = source.alt;
    image.src = link.href;
  }

  for (const grid of document.querySelectorAll(".capture-grid")) {
    const gallery = [...(grid.closest(".capture-gallery") || grid).querySelectorAll(".app-capture > a")];
    grid.querySelectorAll(".app-capture > a").forEach(link => {
      link.addEventListener("click", event => {
        if (event.button !== 0 || event.metaKey || event.ctrlKey || event.shiftKey || event.altKey) return;
        event.preventDefault();
        links = gallery;
        opener = link;
        show(gallery.indexOf(link));
        document.body.classList.add("capture-viewer-open");
        dialog.showModal();
      });
    });
  }

  image.addEventListener("load", () => {
    image.hidden = false;
    message.hidden = true;
  });
  image.addEventListener("error", () => {
    image.hidden = true;
    message.hidden = false;
    message.textContent = "Could not load this capture. Use Open original PNG to retry.";
    console.error("Could not load the Minik capture.", image.src);
  });
  document.querySelector("#capture-lightbox-previous").addEventListener("click", () => show(index - 1));
  document.querySelector("#capture-lightbox-next").addEventListener("click", () => show(index + 1));
  document.querySelector("#capture-lightbox-close").addEventListener("click", () => dialog.close());
  dialog.addEventListener("keydown", event => {
    if (event.metaKey || event.ctrlKey || event.altKey) return;
    if (event.key === "ArrowLeft" || event.key === "ArrowRight") {
      event.preventDefault();
      show(index + (event.key === "ArrowLeft" ? -1 : 1));
    } else if (event.key === "Escape") {
      event.preventDefault();
      dialog.close();
    }
  });
  dialog.addEventListener("click", event => {
    const bounds = dialog.getBoundingClientRect();
    if (event.target === dialog && (event.clientX < bounds.left || event.clientX > bounds.right ||
        event.clientY < bounds.top || event.clientY > bounds.bottom)) dialog.close();
  });
  dialog.addEventListener("close", () => {
    document.body.classList.remove("capture-viewer-open");
    opener.focus({ preventScroll: true });
  });
})();
