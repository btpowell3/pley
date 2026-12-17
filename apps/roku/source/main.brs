' pley for Roku: one scene (components/MainScene.xml), which runs the app.
' The app ends when its screen closes: Back on the first screen.
' args: the launch's parameters. A deep link in them, or in an input event
' while the app runs (the manifest's supports_input_launch), goes to the
' scene, which plays what it names (lib/DeepLink.brs): its contentId and
' mediaType alone, read here, where Roku gives them in any case.
sub Main(args as dynamic)
    screen = CreateObject("roSGScreen")
    port = CreateObject("roMessagePort")
    screen.setMessagePort(port)
    scene = screen.CreateScene("MainScene")
    screen.show()
    if GetInterface(args, "ifAssociativeArray") <> invalid then scene.deepLink = { contentid: args.contentId, mediatype: args.mediaType }
    input = CreateObject("roInput")
    input.setMessagePort(port)
    while true
        msg = wait(0, port)
        if type(msg) = "roSGScreenEvent" and msg.isScreenClosed() then return
        if type(msg) = "roInputEvent" and msg.isInput()
            info = msg.getInfo()
            if GetInterface(info, "ifAssociativeArray") <> invalid then scene.deepLink = { contentid: info.contentId, mediatype: info.mediaType }
        end if
    end while
end sub
