/** Return each ordering of the input items without mutating the input array. */
export function allPermutations(items) {
  return items.length
    ? items.flatMap((item, index) =>
        allPermutations(items.filter((_, candidateIndex) => candidateIndex !== index)).map(
          (rest) => [item, ...rest],
        ),
      )
    : [[]];
}
