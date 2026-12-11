package gallus.oracle;

import com.galenframework.page.Page;
import com.galenframework.page.PageElement;
import com.galenframework.page.Rect;
import com.galenframework.specs.page.Locator;

import java.awt.image.BufferedImage;
import java.io.File;

/**
 * Page and element doubles built from one canonical observation.
 *
 * <p>The double models presence, display, and a whole-pixel area for one
 * object, and throws {@link Unsupported} for lookups it cannot answer honestly
 * (special objects and unsupported page features). {@link Validator} consumes
 * it so the pinned build evaluates the declared observation rather than a
 * browser.
 */
public final class Observations {

    private Observations() {
    }

    /** Thrown when the adapter is asked for something this profile does not model. */
    public static final class Unsupported extends RuntimeException {
        private static final long serialVersionUID = 1L;

        public Unsupported(String detail) {
            super(detail);
        }
    }

    /** Builds a page whose only object has the given observation. */
    public static Page page(Protocol.Observation observation) {
        return new GallusPage(observation == null ? absent() : observation);
    }

    private static Protocol.Observation absent() {
        Protocol.Observation observation = new Protocol.Observation();
        observation.present = false;
        observation.displayed = false;
        return observation;
    }

    private static int toInt(long value) {
        try {
            return Math.toIntExact(value);
        } catch (ArithmeticException overflow) {
            throw new Unsupported("area value is outside the integer range: " + value);
        }
    }

    private static final class GallusPage implements Page {
        private final Protocol.Observation observation;
        private final GallusElement element;

        private GallusPage(Protocol.Observation observation) {
            this.observation = observation;
            this.element = new GallusElement(observation);
        }

        @Override
        public PageElement getObject(Locator objectLocator) {
            return element;
        }

        @Override
        public PageElement getObject(String objectName, Locator objectLocator) {
            return element;
        }

        @Override
        public PageElement getSpecialObject(String objectName) {
            throw new Unsupported(
                    "special object " + objectName + " has no independent observation");
        }

        @Override
        public int getObjectCount(Locator locator) {
            return observation.present ? 1 : 0;
        }

        @Override
        public Page createObjectContextPage(Locator mainObjectLocator) {
            throw new Unsupported("object context pages are not modelled");
        }

        @Override
        public void setScreenshot(File screenshotFile) {
            throw new Unsupported("screenshots are not modelled");
        }

        @Override
        public BufferedImage getScreenshotImage() {
            throw new Unsupported("screenshots are not modelled");
        }

        @Override
        public File getScreenshotFile() {
            throw new Unsupported("screenshots are not modelled");
        }

        @Override
        public String getTitle() {
            throw new Unsupported("page titles are not modelled");
        }

        @Override
        public void switchToFrame(PageElement mainObject) {
            throw new Unsupported("frames are not modelled");
        }

        @Override
        public void switchToParentFrame() {
            throw new Unsupported("frames are not modelled");
        }

        @Override
        public Page createFrameContext(PageElement mainObject) {
            throw new Unsupported("frames are not modelled");
        }
    }

    private static final class GallusElement extends PageElement {
        private final Protocol.Observation observation;

        private GallusElement(Protocol.Observation observation) {
            this.observation = observation;
        }

        @Override
        protected Rect calculateArea() {
            Protocol.Area area = observation.area;
            if (area == null) {
                return new Rect(0, 0, 0, 0);
            }
            return new Rect(toInt(area.left), toInt(area.top),
                    toInt(area.width), toInt(area.height));
        }

        @Override
        public boolean isPresent() {
            return observation.present;
        }

        @Override
        public boolean isVisible() {
            return observation.present && observation.displayed;
        }

        @Override
        public int getWidth() {
            return observation.area == null ? 0 : toInt(observation.area.width);
        }

        @Override
        public int getHeight() {
            return observation.area == null ? 0 : toInt(observation.area.height);
        }

        @Override
        public int getLeft() {
            return observation.area == null ? 0 : toInt(observation.area.left);
        }

        @Override
        public int getTop() {
            return observation.area == null ? 0 : toInt(observation.area.top);
        }

        @Override
        public String getText() {
            throw new Unsupported("element text is not modelled");
        }

        @Override
        public String getCssProperty(String cssPropertyName) {
            throw new Unsupported("CSS properties are not modelled");
        }
    }
}