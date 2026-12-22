// The header title is plain text in the theme, so a click on it follows the logo's link home.
document.addEventListener("click", (event) => {
  if (event.target.closest(".md-header__title")) {
    document.querySelector("a.md-logo")?.click();
  }
});
