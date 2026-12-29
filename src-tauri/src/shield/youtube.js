(() => {
  if (window !== top || !["https://www.youtube.com", "https://m.youtube.com"].includes(location.origin)) return;
  // Observe only the player once bound. Never seek, mute or rewrite player responses.
  let player, clicked, frame;
  const check = () => {
    frame = 0;
    if (!player?.isConnected || !player.classList.contains("ad-showing")) {
      clicked = null;
      return;
    }
    const button = player.querySelector("button.ytp-skip-ad-button, button.ytp-ad-skip-button-modern, button.ytp-ad-skip-button");
    if (!button?.checkVisibility || button.matches(":disabled, [aria-disabled=true]") ||
        button.closest("[hidden], [aria-hidden=true]") || !button.getClientRects().length ||
        !button.checkVisibility({checkOpacity:true, checkVisibilityCSS:true})) {
      clicked = null;
      return;
    }
    if (clicked === button) return;
    clicked = button;
    button.click();
  };
  const schedule = () => {
    if (!player?.classList.contains("ad-showing")) { clicked = null; return; }
    frame ||= requestAnimationFrame(check);
  };
  const observer = new MutationObserver(schedule);
  const locate = new MutationObserver(bind);
  function bind() {
    const next = document.getElementById("movie_player");
    if (!next) {
      if (location.pathname === "/watch" || location.pathname.startsWith("/embed/")) {
        locate.observe(document, {childList:true, subtree:true});
      } else locate.disconnect();
      return;
    }
    locate.disconnect();
    if (player !== next) {
      observer.disconnect();
      player = next;
      clicked = null;
      observer.observe(player, {childList:true, subtree:true, attributes:true,
        attributeFilter:["class", "style", "hidden", "disabled", "aria-disabled", "aria-hidden"]});
    }
    schedule();
  }
  document.addEventListener("yt-navigate-finish", bind);
  document.addEventListener("yt-player-updated", bind);
  bind();
})();
