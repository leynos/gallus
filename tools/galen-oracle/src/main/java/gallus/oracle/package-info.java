/**
 * Development-only adapter that asks the pinned Galen build syntax and
 * validation questions and emits a JSON Lines response.
 *
 * <p>{@link gallus.oracle.Main} owns process lifecycle and the request and
 * response flow; {@link gallus.oracle.Protocol} defines the wire documents;
 * {@link gallus.oracle.Validator} asks Galen for answers;
 * {@link gallus.oracle.Normalizer} projects parsed specifications and pages
 * into the comparison schema; and {@link gallus.oracle.Observations} supplies
 * the page double and its unsupported-operation boundary. The Rust harness
 * ({@code tests/conformance/java.rs}, {@code classify.rs}, and
 * {@code run_dir.rs}) launches this adapter and interprets its response.
 */
package gallus.oracle;
