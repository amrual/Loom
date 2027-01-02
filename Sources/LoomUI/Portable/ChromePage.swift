#if LOOM_PORTABLE
public typealias LoomChromePage = LoomView
#else
import LoomApp
import LoomCore

public typealias LoomChromePage = any LoomPageView

extension LoomMacPageView {
    package static func chrome(_ document: Document, id: String = "chrome", context: LoomUIContext, state: [String: LoomApp.Value] = [:], frame: CGRect = .zero, images: LoomImageSource? = nil,
                       media: LoomNativeControlFactory? = nil, mediaMeasure: LoomNativeControlMeasure? = nil, layers: LoomHostedLayerFactory? = nil, texts: LoomHostText? = nil, startsSources: Bool = true) -> LoomMacPageView {
        var made: LoomMacPageView?
        let destination = Destination { page, _, values, _ in
            let view = LoomMacPageView(page: page, document: document, context: context, values: values, frame: frame, images: nil, media: media, mediaMeasure: mediaMeasure, layers: layers, source: images, texts: texts)
            try page.attach(view.session) { [weak view] in view?.apply($0, context: context.applying($0)) }
            made = view
        }
        let page = try? Page(id, destination, state, .init(), nil)
        guard let made, let page else { preconditionFailure("the document of the engine does not open") }
        made.ownedPage = page
        if startsSources { made.session.activateSources() }
        return made
    }
}
#endif
