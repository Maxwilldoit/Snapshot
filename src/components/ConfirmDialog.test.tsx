import { fireEvent, render, screen } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import { ConfirmDialog } from "./ConfirmDialog";

describe("ConfirmDialog accessibility", () => {
  it("圈定 Tab 焦点并在关闭后恢复先前焦点", () => {
    const outside = document.createElement("button");
    outside.textContent = "outside";
    document.body.appendChild(outside);
    outside.focus();
    const cancel = vi.fn();
    const view = render(
      <ConfirmDialog
        title="删除？"
        body="无法恢复"
        confirmLabel="删除"
        onConfirm={vi.fn()}
        onCancel={cancel}
      />,
    );

    const confirm = screen.getByRole("button", { name: "删除" });
    const close = screen.getByRole("button", { name: "取消" });
    expect(document.activeElement).toBe(confirm);
    fireEvent.keyDown(window, { key: "Tab" });
    expect(document.activeElement).toBe(close);
    fireEvent.keyDown(window, { key: "Tab", shiftKey: true });
    expect(document.activeElement).toBe(confirm);
    fireEvent.keyDown(window, { key: "Escape" });
    expect(cancel).toHaveBeenCalledTimes(1);

    view.unmount();
    expect(document.activeElement).toBe(outside);
    outside.remove();
  });
});
