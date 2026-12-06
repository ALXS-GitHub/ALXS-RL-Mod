import { useQuery } from "@tanstack/react-query";
import { extrasApi } from "./api";

export const extrasKeys = {
  bakkes: ["extras", "bakkes"] as const,
};

export function useBakkesStatus() {
  return useQuery({ queryKey: extrasKeys.bakkes, queryFn: extrasApi.bakkes, staleTime: 60_000 });
}
