import { fireEvent, render, screen } from "@testing-library/react";
import { useState } from "react";
import { describe, expect, it } from "vitest";
import { Choices } from "./Choices";

function Harness() {
  const [value, setValue] = useState("a");
  return (
    <Choices
      ariaLabel="选项"
      value={value}
      onChange={setValue}
      options={[{ value: "a", label: "甲" }, { value: "b", label: "乙" }, { value: "c", label: "丙" }]}
    />
  );
}

describe("Choices keyboard interaction", () => {
  it("支持方向键、Home、End 和漫游 Tab 焦点", () => {
    render(<Harness />);
    const first = screen.getByRole("radio", { name: "甲" });
    first.focus();
    fireEvent.keyDown(first, { key: "ArrowRight" });
    const second = screen.getByRole("radio", { name: "乙" });
    expect(second.getAttribute("aria-checked")).toBe("true");
    expect(second.tabIndex).toBe(0);
    expect(first.tabIndex).toBe(-1);
    expect(document.activeElement).toBe(second);

    fireEvent.keyDown(second, { key: "End" });
    const last = screen.getByRole("radio", { name: "丙" });
    expect(last.getAttribute("aria-checked")).toBe("true");
    expect(document.activeElement).toBe(last);
    fireEvent.keyDown(last, { key: "ArrowRight" });
    expect(first.getAttribute("aria-checked")).toBe("true");
    fireEvent.keyDown(first, { key: "ArrowLeft" });
    expect(last.getAttribute("aria-checked")).toBe("true");
    fireEvent.keyDown(last, { key: "Home" });
    expect(first.getAttribute("aria-checked")).toBe("true");
  });
});
