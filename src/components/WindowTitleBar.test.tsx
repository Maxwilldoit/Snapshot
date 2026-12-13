import { render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { expect, it, vi } from "vitest";
import { setupTauriMock } from "../test/tauri";
import "../styles/main-window.css";
import { WindowControls } from "./WindowTitleBar";

it("keeps the macOS window symbols hidden at rest and reveals the focused control for keyboard users", async () => {
  const invoke = vi.fn();
  setupTauriMock(invoke);
  const user = userEvent.setup();
  const previous = document.documentElement.dataset.surface;
  document.documentElement.dataset.surface = "app";
  try {
    render(<WindowControls variant="mac" onError={vi.fn()} />);
    const controls = [
      ["关闭", "close"],
      ["最小化", "minimize"],
      ["最大化或还原", "toggle_maximize"],
    ];
    const buttons = controls.map(([name]) => screen.getByRole("button", { name }));
    const symbols = buttons.map((button) => button.querySelector('svg[aria-hidden="true"]')!);
    const opacity = () => symbols.map((symbol) => getComputedStyle(symbol).opacity);
    expect(opacity()).toEqual(["0", "0", "0"]);
    for (const [index, [, command]] of controls.entries()) {
      await user.tab();
      expect(document.activeElement).toBe(buttons[index]);
      expect(opacity()).toEqual(buttons.map((_, i) => i === index ? "1" : "0"));
      await user.keyboard("{Enter}");
      expect(invoke).toHaveBeenCalledWith(`plugin:window|${command}`, { label: "main" });
    }
    await user.tab();
    expect(opacity()).toEqual(["0", "0", "0"]);
  } finally {
    if (previous === undefined) delete document.documentElement.dataset.surface;
    else document.documentElement.dataset.surface = previous;
  }
});
