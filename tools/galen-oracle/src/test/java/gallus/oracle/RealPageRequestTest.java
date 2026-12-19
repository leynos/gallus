package gallus.oracle;

import static org.junit.jupiter.api.Assertions.assertDoesNotThrow;
import static org.junit.jupiter.api.Assertions.assertThrows;

import java.util.function.Consumer;

import org.junit.jupiter.api.Test;

/** Unit tests for the request validation at the oracle boundary. */
final class RealPageRequestTest {

    private static RealPageRequest validRequest() {
        RealPageRequest request = new RealPageRequest();
        request.protocol = RealPageRequest.PROTOCOL;
        request.url = "http://127.0.0.1:8000/control.html";
        request.objectName = "checkout";
        request.objectSelector = "#checkout";
        request.readySelector = "[data-test-ready]";
        request.spec = "width 240 to 720 px";
        request.chromeBinary = "/opt/chrome";
        request.chromeDriver = "/opt/chromedriver";
        request.viewport = new RealPageRequest.Viewport();
        request.viewport.width = 1280;
        request.viewport.height = 800;
        request.viewport.dpr = 1.0;
        request.deadlineMillis = 30_000L;
        return request;
    }

    private static void assertRejected(Consumer<RealPageRequest> mutate) {
        RealPageRequest request = validRequest();
        mutate.accept(request);
        assertThrows(IllegalArgumentException.class, request::validate);
    }

    @Test
    void acceptsACompleteRequest() {
        RealPageRequest request = validRequest();
        assertDoesNotThrow(request::validate);
    }

    @Test
    void rejectsAnUnsupportedOrMissingProtocol() {
        assertRejected(request -> request.protocol = null);
        assertRejected(request -> request.protocol = "gallus.real-page/2");
    }

    @Test
    void rejectsMissingOrBlankUrlAndSelectors() {
        assertRejected(request -> request.url = null);
        assertRejected(request -> request.url = " ");
        assertRejected(request -> request.objectName = null);
        assertRejected(request -> request.objectName = " ");
        assertRejected(request -> request.objectSelector = null);
        assertRejected(request -> request.objectSelector = "");
        assertRejected(request -> request.readySelector = null);
        assertRejected(request -> request.readySelector = "  ");
    }

    @Test
    void rejectsMissingOrBlankSpecAndBinaries() {
        assertRejected(request -> request.spec = null);
        assertRejected(request -> request.spec = "");
        assertRejected(request -> request.chromeBinary = null);
        assertRejected(request -> request.chromeBinary = " ");
        assertRejected(request -> request.chromeDriver = null);
        assertRejected(request -> request.chromeDriver = "");
    }

    @Test
    void rejectsMissingOrInvalidViewportDimensions() {
        assertRejected(request -> request.viewport = null);
        assertRejected(request -> request.viewport.width = null);
        assertRejected(request -> request.viewport.width = 0);
        assertRejected(request -> request.viewport.width = -1);
        assertRejected(request -> request.viewport.height = null);
        assertRejected(request -> request.viewport.height = 0);
        assertRejected(request -> request.viewport.height = -1);
    }

    @Test
    void rejectsMissingOrInvalidDevicePixelRatio() {
        assertRejected(request -> request.viewport.dpr = null);
        assertRejected(request -> request.viewport.dpr = 0.0);
        assertRejected(request -> request.viewport.dpr = -1.0);
        assertRejected(request -> request.viewport.dpr = Double.NaN);
        assertRejected(request -> request.viewport.dpr = Double.POSITIVE_INFINITY);
    }

    @Test
    void rejectsANonPositiveDeadline() {
        assertRejected(request -> request.deadlineMillis = 0L);
        assertRejected(request -> request.deadlineMillis = -1L);
    }
}
