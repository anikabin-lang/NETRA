import type { ReactNode } from "react";
import { ShieldCheck } from "lucide-react";

export default function AuthLayout({ children }: { children: ReactNode }) {
  return (
    <main className="bg-muted/40 flex min-h-svh flex-col items-center justify-center gap-6 p-6">
      <div className="flex items-center gap-2">
        <ShieldCheck className="text-primary size-7" aria-hidden />
        <div>
          <p className="font-heading text-xl leading-none font-semibold tracking-tight">NETRA</p>
          <p className="text-muted-foreground text-xs">Financial scam prevention for MSMEs</p>
        </div>
      </div>
      <div className="w-full max-w-sm">{children}</div>
    </main>
  );
}
