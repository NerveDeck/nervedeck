import { Component } from "react";
import { Button } from "@/components/ui/button";
import { api } from "@/lib/tauri";
import { strings } from "@/lib/i18n";

/// A render error would otherwise leave a blank window.
export class ErrorBoundary extends Component {
  state = { error: null };

  static getDerivedStateFromError(error) {
    return { error };
  }

  componentDidCatch(error, info) {
    console.error("UI error:", error, info?.componentStack);
  }

  render() {
    if (!this.state.error) return this.props.children;
    const t = strings.errorScreen;
    return (
      <div className="flex h-screen items-center justify-center bg-background p-6 text-foreground">
        <div className="flex max-w-md flex-col items-center gap-4 rounded-2xl border border-border bg-card px-8 py-8 text-center shadow-lg">
          <span className="text-base font-semibold">{t.title}</span>
          <p className="text-sm text-muted-foreground">{t.body}</p>
          <div className="flex gap-2">
            <Button type="button" onClick={() => window.location.reload()}>{t.reload}</Button>
            <Button type="button" variant="outline" onClick={() => api.openLogsFolder().catch(() => {})}>{t.logs}</Button>
          </div>
        </div>
      </div>
    );
  }
}
