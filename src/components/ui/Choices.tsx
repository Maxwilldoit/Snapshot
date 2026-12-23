import { useSlidingMark } from "../../lib/motion";

/**
 * 几个互斥选项：选中的是墨色加一道下划线，其余是灰字。
 * 取代原来的分段胶囊——胶囊的底色和边框在这里不带来任何信息。
 */
export function Choices<T extends string>({
  value,
  options,
  onChange,
  ariaLabel,
  className = "",
}: {
  value: T;
  options: Array<{ value: T; label: string }>;
  onChange: (next: T) => void;
  ariaLabel: string;
  className?: string;
}) {
  // 选中线从旧选项滑到新选项
  const ref = useSlidingMark<HTMLDivElement>(value);
  const selectedIndex = Math.max(0, options.findIndex((option) => option.value === value));
  const move = (index: number) => {
    const nextIndex = (index + options.length) % options.length;
    const next = options[nextIndex];
    if (!next) return;
    onChange(next.value);
    ref.current?.querySelectorAll<HTMLButtonElement>("[role=radio]")[nextIndex]?.focus();
  };
  return (
    <div ref={ref} className={`choices has-mark ${className}`} role="radiogroup" aria-label={ariaLabel}>
      {options.map((option, index) => (
        <button
          key={option.value}
          type="button"
          role="radio"
          aria-checked={value === option.value}
          tabIndex={index === selectedIndex ? 0 : -1}
          className={`choice ${value === option.value ? "is-on" : ""}`}
          onClick={() => onChange(option.value)}
          onKeyDown={(event) => {
            const next = event.key === "ArrowRight" || event.key === "ArrowDown"
              ? index + 1
              : event.key === "ArrowLeft" || event.key === "ArrowUp"
                ? index - 1
                : event.key === "Home"
                  ? 0
                  : event.key === "End"
                    ? options.length - 1
                    : null;
            if (next === null) return;
            event.preventDefault();
            move(next);
          }}
        >
          {option.label}
        </button>
      ))}
    </div>
  );
}
