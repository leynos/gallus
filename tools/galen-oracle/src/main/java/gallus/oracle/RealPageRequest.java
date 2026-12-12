package gallus.oracle;

import com.fasterxml.jackson.annotation.JsonIgnoreProperties;

/**
 * One real-page request read by {@link RealPageMain}.
 *
 * <p>The request names a served page, the object and readiness selectors, the
 * specification line to validate, the pinned browser and driver binaries, and
 * the exact viewport to establish before navigation. The adapter refuses a
 * request that omits any of these; it has no ambient defaults for paths.
 */
@JsonIgnoreProperties(ignoreUnknown = true)
public final class RealPageRequest {

    public static final String PROTOCOL = "gallus.real-page/1";

    public String protocol;
    public String url;
    public String objectName;
    public String objectSelector;
    public String readySelector;
    public String spec;
    public String chromeBinary;
    public String chromeDriver;
    public Viewport viewport;
    public long deadlineMillis = 30_000L;

    /** The requested layout viewport and device pixel ratio. */
    @JsonIgnoreProperties(ignoreUnknown = true)
    public static final class Viewport {
        public Integer width;
        public Integer height;
        public Double dpr;
    }

    /** Throws when a required field is missing or unusable. */
    public void validate() {
        validateProtocol();
        validateRequiredFields();
        validateViewport();
        validateDeadline();
    }

    private void validateProtocol() {
        if (!PROTOCOL.equals(protocol)) {
            throw new IllegalArgumentException("unsupported protocol: " + protocol);
        }
    }

    private void validateRequiredFields() {
        require(url, "url");
        require(objectName, "objectName");
        require(objectSelector, "objectSelector");
        require(readySelector, "readySelector");
        require(spec, "spec");
        require(chromeBinary, "chromeBinary");
        require(chromeDriver, "chromeDriver");
    }

    private void validateViewport() {
        if (!isValidViewport(viewport)) {
            throw new IllegalArgumentException(
                    "request must supply a viewport with positive finite dimensions");
        }
    }

    private static boolean isValidViewport(Viewport candidate) {
        if (candidate == null) {
            return false;
        }
        if (candidate.width == null) {
            return false;
        }
        if (candidate.height == null) {
            return false;
        }
        if (candidate.dpr == null) {
            return false;
        }
        if (candidate.width <= 0) {
            return false;
        }
        if (candidate.height <= 0) {
            return false;
        }
        if (!(candidate.dpr > 0.0)) {
            return false;
        }
        return !Double.isInfinite(candidate.dpr);
    }

    private void validateDeadline() {
        if (deadlineMillis <= 0) {
            throw new IllegalArgumentException("deadlineMillis must be positive");
        }
    }

    private static void require(String value, String field) {
        if (value == null || value.trim().isEmpty()) {
            throw new IllegalArgumentException("request has no " + field);
        }
    }
}
