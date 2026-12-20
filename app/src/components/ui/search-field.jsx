import { Search, X } from "lucide-react";
import { Input } from "@/components/ui/input";
import { cn } from "@/lib/utils";

/// An Input with a search glyph and a clear button once there's text.
export function SearchField({ value, onChange, placeholder, className, autoFocus, ...props }) {
  return (
    <div className={cn("relative flex items-center", className)}>
      <Search className="pointer-events-none absolute left-2.5 h-4 w-4 text-muted-foreground" />
      <Input
        type="search"
        value={value}
        autoFocus={autoFocus}
        onChange={(e) => onChange(e.target.value)}
        onKeyDown={(e) => { if (e.key === "Escape" && value) { e.stopPropagation(); onChange(""); } }}
        placeholder={placeholder}
        className="pl-8 pr-8 [&::-webkit-search-cancel-button]:hidden"
        {...props}
      />
      {value ? (
        <button type="button" aria-label="Clear" onClick={() => onChange("")} className="absolute right-2.5 text-muted-foreground hover:text-foreground">
          <X className="h-4 w-4" />
        </button>
      ) : null}
    </div>
  );
}
