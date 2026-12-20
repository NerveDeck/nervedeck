import { useEffect, useMemo, useRef, useState } from "react";
import { Check, ChevronsUpDown } from "lucide-react";

import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { Popover, PopoverAnchor, PopoverContent } from "@/components/ui/popover";
import { Command, CommandEmpty, CommandGroup, CommandItem, CommandList } from "@/components/ui/command";
import { cn } from "@/lib/utils";

function normalize(text) {
  return String(text ?? "").trim().toLowerCase();
}

function normalizeValue(value) {
  if (value && typeof value === "object") {
    const normalized = String(value.value ?? "");
    return { ...value, label: String(value.label ?? normalized), value: normalized };
  }
  const normalized = String(value ?? "");
  return { label: normalized, value: normalized };
}

export function Combobox({
  value,
  onValueChange,
  onCommit,
  options = [],
  placeholder = "",
  emptyLabel = "No matching options",
  disabled = false,
}) {
  const anchorRef = useRef(null);
  const inputRef = useRef(null);
  const [open, setOpen] = useState(false);
  const [anchorWidth, setAnchorWidth] = useState(0);
  const normalizedValue = normalizeValue(value);
  const [inputValue, setInputValue] = useState(normalizedValue.label);

  useEffect(() => {
    if (!anchorRef.current) return;
    const updateWidth = () => setAnchorWidth(anchorRef.current?.offsetWidth ?? 0);
    updateWidth();
    const observer = new ResizeObserver(updateWidth);
    observer.observe(anchorRef.current);
    return () => observer.disconnect();
  }, []);

  useEffect(() => {
    setInputValue(normalizedValue.label);
  }, [normalizedValue.label, normalizedValue.value]);

  const query = normalize(inputValue);
  const filtered = useMemo(() => {
    if (!query) return options;
    return options.filter((option) => {
      const haystack = [option.label, option.value, ...(option.keywords ?? [])]
        .map(normalize)
        .join(" ");
      return haystack.includes(query);
    });
  }, [options, query]);

  const commitValue = (nextValue) => {
    setInputValue(nextValue.label);
    onValueChange(nextValue);
    onCommit?.(nextValue);
  };

  return (
    <Popover open={open && !disabled} onOpenChange={setOpen}>
      <PopoverAnchor asChild>
        <div ref={anchorRef} className="relative">
          <Input
            ref={inputRef}
            value={inputValue}
            placeholder={placeholder}
            disabled={disabled}
            onFocus={() => setOpen(true)}
            onChange={(e) => {
              const nextValue = { label: e.target.value, value: e.target.value };
              setInputValue(e.target.value);
              onValueChange(nextValue);
              setOpen(true);
            }}
            onBlur={() => onCommit?.(normalizeValue(value))}
            className="pr-9"
          />
          <Button
            type="button"
            variant="ghost"
            size="icon"
            className="absolute right-1 top-1/2 h-7 w-7 -translate-y-1/2"
            disabled={disabled}
            onMouseDown={(e) => e.preventDefault()}
            onClick={() => {
              if (!disabled) {
                setOpen((wasOpen) => !wasOpen);
                inputRef.current?.focus();
              }
            }}
            aria-label="Toggle suggestions"
          >
            <ChevronsUpDown className="opacity-50" />
          </Button>
        </div>
      </PopoverAnchor>
      <PopoverContent
        align="start"
        className="p-0"
        sideOffset={3}
        style={anchorWidth > 0 ? { width: `${anchorWidth}px` } : undefined}
        onOpenAutoFocus={(e) => e.preventDefault()}
      >
        <Command shouldFilter={false}>
          <CommandList>
            {filtered.length === 0 ? (
              <CommandEmpty>{emptyLabel}</CommandEmpty>
            ) : (
              <CommandGroup>
                {filtered.map((option) => {
                  const selected = option.value === normalizedValue.value;
                  return (
                    <CommandItem
                      key={option.value}
                      value={`${option.label} ${option.value}`}
                      onMouseDown={(e) => e.preventDefault()}
                      onSelect={() => {
                        commitValue(option);
                        setOpen(false);
                        inputRef.current?.focus();
                      }}
                    >
                      <Check className={cn("shrink-0", selected ? "opacity-100" : "opacity-0")} />
                      <div className="min-w-0 flex-1">
                        <div className="truncate">{option.label}</div>
                        {option.label !== option.value && (
                          <div className="truncate text-xs text-muted-foreground">
                            {option.value}
                          </div>
                        )}
                      </div>
                    </CommandItem>
                  );
                })}
              </CommandGroup>
            )}
          </CommandList>
        </Command>
      </PopoverContent>
    </Popover>
  );
}
