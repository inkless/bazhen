// The Copy buttons: each copies its command, without the "$ " prompt, and says how that went.
async function copy(button) {
  const text = document.getElementById(button.dataset.copy).textContent.replace(/^\$ /gm, "");
  try {
    await navigator.clipboard.writeText(text);
    button.textContent = "Copied";
  } catch {
    button.textContent = "Copy failed";
  }
  setTimeout(() => {
    button.textContent = "Copy";
  }, 1600);
}

for (const button of document.querySelectorAll("button[data-copy]")) {
  button.addEventListener("click", () => void copy(button));
}
