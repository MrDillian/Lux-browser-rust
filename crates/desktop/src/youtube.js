// Local, origin-scoped rules only. Subscription data never becomes JavaScript.
(() => {
  'use strict';
  if (location.protocol !== 'https:' ||
      !['youtube.com', 'www.youtube.com', 'm.youtube.com', 'www.youtube-nocookie.com'].includes(location.hostname)) return;

  // Keep the content stream and captions intact. Only discard separate ad metadata.
  function clean(player) {
    if (player?.videoDetails?.videoId && player.playabilityStatus?.status === 'OK') {
      for (const key of ['adPlacements', 'adSlots', 'playerAds']) Reflect.deleteProperty(player, key);
    }
    return player;
  }
  if (!Object.getOwnPropertyDescriptor(window, 'ytInitialPlayerResponse')) {
    let current;
    Object.defineProperty(window, 'ytInitialPlayerResponse', {
      configurable: true, enumerable: true,
      get() { return current; },
      set(value) { current = clean(value); }
    });
  }
  const parse = Response.prototype.json;
  Response.prototype.json = function (...args) {
    const result = Reflect.apply(parse, this, args);
    if (!this.url) return result;
    const url = new URL(this.url);
    return url.origin === location.origin && url.pathname === '/youtubei/v1/player'
      ? result.then(clean) : result;
  };

  function stylePage() {
    const style = document.createElement('style');
    style.textContent = `
      ytd-ad-slot-renderer, ytd-in-feed-ad-layout-renderer, ytd-promoted-sparkles-web-renderer,
      ytd-display-ad-renderer, ytd-promoted-video-renderer, ytd-companion-slot-renderer,
      ytd-player-legacy-desktop-watch-ads-renderer, ytm-promoted-sparkles-web-renderer,
      #masthead-ad, .ytp-ad-overlay-container, ytd-rich-item-renderer:has(ytd-ad-slot-renderer)
      { display:none !important; }`;
    document.documentElement.append(style);
  }
  if (document.documentElement) stylePage();
  else document.addEventListener('DOMContentLoaded', stylePage, {once:true});
})();
