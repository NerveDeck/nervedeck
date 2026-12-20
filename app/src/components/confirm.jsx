// `confirm()`: a macOS-style alert (app icon, bold title, message, equal-width
// buttons; HIG "Alerts") that resolves to true when the action is chosen.
import { createContext, useCallback, useContext, useRef, useState } from "react";
import {
  AlertDialog, AlertDialogAction, AlertDialogCancel, AlertDialogContent,
  AlertDialogDescription, AlertDialogFooter, AlertDialogHeader, AlertDialogTitle,
} from "@/components/ui/alert-dialog";
import { buttonVariants } from "@/components/ui/button";
import { strings } from "@/lib/i18n";

const ConfirmContext = createContext(async () => true);

export const useConfirm = () => useContext(ConfirmContext);

export function ConfirmProvider({ children }) {
  const [req, setReq] = useState(null);
  const resolver = useRef(null);
  const confirm = useCallback((opts) => new Promise((resolve) => {
    resolver.current?.(false);
    resolver.current = resolve;
    setReq(opts);
  }), []);
  const close = (result) => { resolver.current?.(result); resolver.current = null; setReq(null); };
  return (
    <ConfirmContext.Provider value={confirm}>
      {children}
      <AlertDialog open={!!req} onOpenChange={(open) => { if (!open) close(false); }}>
        <AlertDialogContent>
          <AlertDialogHeader>
            <AlertDialogTitle>{req?.title}</AlertDialogTitle>
            {req?.message && <AlertDialogDescription>{req.message}</AlertDialogDescription>}
          </AlertDialogHeader>
          <AlertDialogFooter>
            <AlertDialogCancel onClick={() => close(false)}>{req?.cancelLabel ?? strings.common.cancel ?? "Cancel"}</AlertDialogCancel>
            <AlertDialogAction
              className={req?.destructive ? buttonVariants({ variant: "destructive" }) + " w-full" : undefined}
              onClick={() => close(true)}
            >
              {req?.confirmLabel ?? "OK"}
            </AlertDialogAction>
          </AlertDialogFooter>
        </AlertDialogContent>
      </AlertDialog>
    </ConfirmContext.Provider>
  );
}
