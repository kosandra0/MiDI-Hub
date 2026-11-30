// jsdom lacks these browser features.
window.matchMedia ??= (query: string) =>
  ({ matches: false, media: query, addEventListener: () => {}, removeEventListener: () => {} }) as unknown as MediaQueryList;
HTMLDialogElement.prototype.showModal ??= function (this: HTMLDialogElement) {
  this.open = true;
  // Like a browser: focus moves to the autofocus element, else the first focusable one.
  const target = this.querySelector<HTMLElement>("[autofocus]") ?? this.querySelector<HTMLElement>("button, input, select, textarea");
  target?.focus();
};
HTMLDialogElement.prototype.close ??= function (this: HTMLDialogElement) {
  this.open = false;
};
