import { useState } from "react";
import { Button } from "@/components/ui/button";
import {
  Dialog, DialogContent, DialogDescription, DialogFooter, DialogHeader, DialogTitle,
} from "@/components/ui/dialog";
import { strings } from "@/lib/i18n";

const STEPS = ["welcome", "surface", "sidebar", "add_profile", "editor", "actions", "inspector", "done"];

/// The welcome tour, as a sheet over the window:
/// one step at a time with Skip, Back and Next/Finish.
export function Onboarding({ onClose }) {
  const [index, setIndex] = useState(0);
  const id = STEPS[index];
  const text = strings.onboarding[id];
  const last = index === STEPS.length - 1;
  const progress = strings.onboarding.progress
    .replace("{n}", String(index + 1))
    .replace("{total}", String(STEPS.length));

  return (
    <Dialog open onOpenChange={(open) => { if (!open) onClose(); }}>
      <DialogContent className="max-w-[420px]" onInteractOutside={(e) => e.preventDefault()}>
        <DialogHeader>
          <p className="text-xs font-semibold text-muted-foreground">{progress}</p>
          <DialogTitle>{text.title}</DialogTitle>
          <DialogDescription>{text.body}</DialogDescription>
        </DialogHeader>
        <DialogFooter className="items-center sm:justify-between">
          <div>
            {!last && <Button variant="ghost" onClick={onClose}>{strings.onboarding.skip}</Button>}
          </div>
          <div className="flex gap-2">
            {index > 0 && <Button variant="outline" onClick={() => setIndex((i) => i - 1)}>{strings.onboarding.back}</Button>}
            <Button autoFocus onClick={() => (last ? onClose() : setIndex((i) => i + 1))}>
              {last ? strings.onboarding.finish : strings.onboarding.next}
            </Button>
          </div>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}
