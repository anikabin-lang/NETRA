import { Suspense } from "react";

import { VendorDetail } from "@/components/vendors/vendor-detail";

export default function VendorPage() {
  return (
    <Suspense fallback={<p className="text-muted-foreground text-sm">Loading vendor…</p>}>
      <VendorDetail />
    </Suspense>
  );
}
