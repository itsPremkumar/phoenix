/** Create a controllable Storage stand-in for browser preference tests. */
export function createMemoryStorage(initial = {}, { throwOn = null } = {}) {
  const map = new Map(Object.entries(initial));
  return {
    map,
    getItem: (key) => {
      if (throwOn === "get") throw new Error("storage disabled");
      return map.has(key) ? map.get(key) : null;
    },
    setItem: (key, value) => {
      if (throwOn === "set") throw new Error("quota exceeded");
      map.set(key, value);
    },
    removeItem: (key) => {
      if (throwOn === "remove") throw new Error("storage disabled");
      map.delete(key);
    },
  };
}
